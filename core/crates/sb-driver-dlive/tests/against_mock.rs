// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! dLive driver tests against the fake console. Mock-tested only: no real console has been tried.

use std::time::Duration;

use sb_driver_api::{DeviceConfig, Driver, DriverEvent, Health, MeterRequest, Source};
use sb_driver_dlive::{DliveDriver, DliveOptions, Layout};
use sb_driver_mock::{MockDlive, MockDliveOptions};
use sb_model::Value;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::{Instant, sleep, timeout};

// The default base MIDI channel is 12, which is index 11. Strip types use 11 to 15.
const BASE: u8 = 11;

fn fast() -> DliveOptions {
    DliveOptions {
        layout: Layout {
            inputs: 6,
            send_inputs: 6,
            groups: 2,
            auxes: 3,
            matrices: 2,
            mains: 2,
            dcas: 4,
            mute_groups: 4,
            scenes: 10,
        },
        heartbeat: Duration::from_millis(100),
        lost_after: Duration::from_millis(800),
        backoff: vec![Duration::from_millis(100), Duration::from_millis(200)],
        connect_timeout: Duration::from_millis(1000),
        max_messages_per_second: 5000,
        ..DliveOptions::default()
    }
}

async fn setup() -> (MockDlive, DliveDriver, UnboundedReceiver<DriverEvent>) {
    let mock = MockDlive::start(MockDliveOptions::default()).await.unwrap();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut d = DliveDriver::new(fast());
    let cfg = DeviceConfig {
        device_id: "dl".into(),
        address: mock.addr(),
        max_messages_per_second: None,
    };
    d.connect(&cfg, tx).await.unwrap();
    d.refresh(sb_driver_api::RefreshScope::All).await.unwrap();
    assert!(d.wait_idle(Duration::from_millis(100), Duration::from_secs(8)).await);
    (mock, d, rx)
}

async fn wait_for(rx: &mut UnboundedReceiver<DriverEvent>, mut f: impl FnMut(&DriverEvent) -> bool) -> DriverEvent {
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let e = timeout(left, rx.recv()).await.expect("timed out").expect("open");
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
async fn everything_is_read_at_connect() {
    let (_mock, d, _rx) = setup().await;
    assert_eq!(d.kind(), "dlive");
    let t = d.tree();
    let readable = t.params().iter().filter(|p| !p.path.starts_with("scene/")).count();
    until(|| d.loaded_count() == readable).await;
    assert_eq!(d.value("ch/01/mute"), Some(Value::Bool(false)));
    assert_eq!(d.value("ch/01/fader"), Some(Value::Number(0.0)));
    assert_eq!(d.value("ch/01/send/01/level"), Some(Value::Number(-90.0)));
    assert_eq!(d.value("ch/01/send/01/on"), Some(Value::Bool(false)));
    assert_eq!(d.value("main/02/fader"), Some(Value::Number(0.0)));
}

#[tokio::test]
async fn connect_fails_cleanly_when_nothing_answers() {
    let mock = MockDlive::start(MockDliveOptions::default()).await.unwrap();
    let addr = mock.addr();
    drop(mock);
    sleep(Duration::from_millis(50)).await;
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut d = DliveDriver::new(fast());
    let cfg = DeviceConfig {
        device_id: "dl".into(),
        address: addr,
        max_messages_per_second: None,
    };
    assert!(d.connect(&cfg, tx).await.is_err());
}

#[tokio::test]
async fn sets_reach_the_console_on_the_right_channels() {
    let (mock, d, mut rx) = setup().await;
    d.set("ch/03/fader", Value::Number(-10.0)).await.unwrap();
    wait_for(
        &mut rx,
        |e| matches!(e, DriverEvent::ValueChanged { path, source: Source::Local, .. } if path == "ch/03/fader"),
    )
    .await;
    until(|| mock.fader(BASE, 2) == 87).await;
    d.set("aux/02/mute", Value::Bool(true)).await.unwrap();
    until(|| mock.mute(BASE + 2, 1)).await;
    d.set("main/01/fader", Value::Number(5.0)).await.unwrap();
    until(|| mock.fader(BASE + 4, 0x30) == 117).await;
    d.set("dca/03/mute", Value::Bool(true)).await.unwrap();
    until(|| mock.mute(BASE + 4, 0x36 + 2)).await;
    d.set("mutegroup/2/mute", Value::Bool(true)).await.unwrap();
    until(|| mock.mute(BASE + 4, 0x4E + 1)).await;
    d.set("ch/02/send/03/level", Value::Number(0.0)).await.unwrap();
    until(|| mock.send_level(BASE, 1, BASE + 2, 2) == 107).await;
    d.set("ch/02/send/03/on", Value::Bool(true)).await.unwrap();
    until(|| mock.send_on(BASE, 1, BASE + 2, 2)).await;
    d.set("ch/04/name", Value::Text("Snare top mic".into())).await.unwrap();
    until(|| mock.name(BASE, 3) == "Snare to").await;
    assert_eq!(d.tree().param("ch/04/fader").unwrap().name, "Snare to fader");
    assert!(d.set("ch/04/mute", Value::Number(1.0)).await.is_err());
    assert!(d.set("ch/40/fader", Value::Number(0.0)).await.is_err());
}

#[tokio::test]
async fn scenes_are_recalled_with_bank_and_program() {
    let (mock, d, _rx) = setup().await;
    d.trigger("scene/007/recall").await.unwrap();
    until(|| mock.recalled_scenes() == vec![7]).await;
    assert!(d.trigger("ch/01/mute").await.is_err());
}

#[tokio::test]
async fn changes_made_on_the_console_arrive() {
    let (mock, d, mut rx) = setup().await;
    mock.surface_mute(BASE, 5, true);
    let e = wait_for(
        &mut rx,
        |e| matches!(e, DriverEvent::ValueChanged { path, value: Value::Bool(true), .. } if path == "ch/06/mute"),
    )
    .await;
    assert!(matches!(
        e,
        DriverEvent::ValueChanged {
            source: Source::Device,
            ..
        }
    ));
    mock.surface_fader(BASE + 2, 0, 127);
    wait_for(
        &mut rx,
        |e| matches!(e, DriverEvent::ValueChanged { path, value: Value::Number(v), .. } if path == "aux/01/fader" && *v == 10.0),
    )
    .await;
    mock.surface_name(BASE, 0, "Kick");
    wait_for(&mut rx, |e| matches!(e, DriverEvent::TreeChanged)).await;
    assert_eq!(d.tree().param("ch/01/fader").unwrap().name, "Kick fader");
}

#[tokio::test]
async fn unplug_is_noticed_and_recovered() {
    let (mock, d, mut rx) = setup().await;
    assert!(!d.capabilities().meters);
    assert!(d.meters(MeterRequest::Start(vec![])).await.is_err());
    mock.set_online(false);
    wait_for(&mut rx, |e| matches!(e, DriverEvent::Health(Health::Lost))).await;
    mock.surface_mute(BASE, 0, true);
    mock.set_online(true);
    wait_for(&mut rx, |e| matches!(e, DriverEvent::Health(Health::Connected))).await;
    until(|| mock.client_count() == 1).await;
    until(|| d.value("ch/01/mute") == Some(Value::Bool(true))).await;
}
