// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Soundcraft driver tests against the fake mixer. Mock-tested only: no real mixer has been tried.

use std::time::Duration;

use sb_driver_api::{DeviceConfig, Driver, DriverEvent, Health, MeterRequest, Source};
use sb_driver_mock::{MockSoundcraft, MockSoundcraftOptions};
use sb_driver_soundcraft::{SoundcraftDriver, SoundcraftOptions};
use sb_model::Value;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::{Instant, sleep, timeout};

fn fast() -> SoundcraftOptions {
    SoundcraftOptions {
        keepalive: Duration::from_millis(100),
        lost_after: Duration::from_millis(1500),
        backoff: vec![Duration::from_millis(100), Duration::from_millis(200)],
        connect_timeout: Duration::from_millis(1000),
        dump_settle: Duration::from_millis(150),
        min_gap: Duration::from_millis(1),
        path: "/".into(),
    }
}

async fn setup(o: MockSoundcraftOptions) -> (MockSoundcraft, SoundcraftDriver, UnboundedReceiver<DriverEvent>) {
    let mock = MockSoundcraft::start(o).await.unwrap();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut d = SoundcraftDriver::new(fast());
    let cfg = DeviceConfig {
        device_id: "ui".into(),
        address: mock.addr(),
        max_messages_per_second: None,
    };
    d.connect(&cfg, tx).await.unwrap();
    (mock, d, rx)
}

async fn wait_for(rx: &mut UnboundedReceiver<DriverEvent>, mut f: impl FnMut(&DriverEvent) -> bool) -> DriverEvent {
    let deadline = Instant::now() + Duration::from_secs(4);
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
async fn the_tree_follows_what_the_mixer_reports() {
    let (_mock, d, _rx) = setup(MockSoundcraftOptions {
        inputs: 12,
        auxes: 4,
        demo_names: true,
        ..Default::default()
    })
    .await;
    assert_eq!(d.kind(), "soundcraft");
    let t = d.tree();
    assert!(t.param("ch/12/fader").is_some());
    assert!(t.param("ch/13/fader").is_none(), "a Ui12 has 12 inputs");
    assert!(t.param("aux/04/fader").is_some());
    assert!(t.param("aux/05/fader").is_none());
    assert!(t.param("ch/01/send/a04/level").is_some());
    assert!(t.param("ch/01/send/a05/level").is_none());
    assert_eq!(t.param("ch/01/fader").unwrap().name, "Vocal 1 fader");
    assert!(t.param("main/lr/fader").is_some());
    // Everything arrived in the dump, nothing to ask for.
    let readable = t.params().len();
    let missing: Vec<String> = t
        .params()
        .iter()
        .filter(|p| d.value(&p.path).is_none())
        .map(|p| p.path.clone())
        .collect();
    assert!(missing.is_empty(), "no value for {missing:?} of {readable}");
    let Some(Value::Number(f)) = d.value("ch/01/fader") else {
        panic!("no fader value")
    };
    assert!(f.abs() < 2.0, "level 0.75 should be near 0 dB, got {f}");
    assert_eq!(d.value("ch/01/mute"), Some(Value::Bool(false)));
    assert_eq!(d.value("ch/01/pan"), Some(Value::Number(0.0)));
    assert_eq!(d.value("ch/01/send/a01/level"), Some(Value::Number(-90.0)));
}

#[tokio::test]
async fn connect_fails_cleanly_when_nothing_answers() {
    let mock = MockSoundcraft::start(MockSoundcraftOptions::default()).await.unwrap();
    let addr = mock.addr();
    drop(mock);
    sleep(Duration::from_millis(50)).await;
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut d = SoundcraftDriver::new(fast());
    let cfg = DeviceConfig {
        device_id: "ui".into(),
        address: addr,
        max_messages_per_second: None,
    };
    let err = d.connect(&cfg, tx).await.unwrap_err();
    assert!(err.to_string().contains("did not answer"));
}

#[tokio::test]
async fn sets_reach_the_mixer_in_its_own_terms() {
    let (mock, d, mut rx) = setup(MockSoundcraftOptions::default()).await;
    d.set("ch/03/fader", Value::Number(-10.0)).await.unwrap();
    wait_for(
        &mut rx,
        |e| matches!(e, DriverEvent::ValueChanged { path, source: Source::Local, .. } if path == "ch/03/fader"),
    )
    .await;
    until(|| mock.received().iter().any(|l| l.starts_with("SETD^i.2.mix^0.5"))).await;

    d.set("ch/03/mute", Value::Bool(true)).await.unwrap();
    until(|| mock.get("i.2.mute").as_deref() == Some("1")).await;
    d.set("ch/03/pan", Value::Number(100.0)).await.unwrap();
    until(|| mock.get("i.2.pan").as_deref() == Some("1")).await;
    d.set("ch/03/send/a02/level", Value::Number(10.0)).await.unwrap();
    until(|| mock.get("i.2.aux.1.value").as_deref() == Some("1")).await;
    d.set("main/lr/fader", Value::Number(-90.0)).await.unwrap();
    until(|| mock.get("m.mix").as_deref() == Some("0")).await;
    d.set("vca/02/mute", Value::Bool(true)).await.unwrap();
    until(|| mock.get("v.1.mute").as_deref() == Some("1")).await;

    d.set("ch/03/name", Value::Text("lead ^vox".into())).await.unwrap();
    wait_for(&mut rx, |e| matches!(e, DriverEvent::TreeChanged)).await;
    assert_eq!(d.tree().param("ch/03/mute").unwrap().name, "LEAD VOX mute");
    until(|| mock.get("i.2.name").as_deref() == Some("LEAD VOX")).await;
    assert!(mock.received().iter().any(|l| l == "SETS^i.2.name^LEAD VOX"));

    assert!(d.set("ch/03/mute", Value::Number(1.0)).await.is_err());
    assert!(d.set("ch/40/fader", Value::Number(0.0)).await.is_err());
}

#[tokio::test]
async fn mute_groups_change_one_bit_of_the_mask() {
    let (mock, d, mut rx) = setup(MockSoundcraftOptions::default()).await;
    d.set("mutegroup/3/mute", Value::Bool(true)).await.unwrap();
    until(|| mock.get("mgmask").as_deref() == Some("4")).await;
    d.set("mutegroup/1/mute", Value::Bool(true)).await.unwrap();
    until(|| mock.get("mgmask").as_deref() == Some("5")).await;
    d.set("mutegroup/3/mute", Value::Bool(false)).await.unwrap();
    until(|| mock.get("mgmask").as_deref() == Some("1")).await;
    // Someone else changes the mask: both groups follow.
    mock.surface_set("mgmask", "2");
    wait_for(
        &mut rx,
        |e| matches!(e, DriverEvent::ValueChanged { path, value: Value::Bool(true), source: Source::Device } if path == "mutegroup/2/mute"),
    )
    .await;
    assert_eq!(d.value("mutegroup/1/mute"), Some(Value::Bool(false)));
}

#[tokio::test]
async fn changes_from_other_clients_arrive_and_keepalive_is_sent() {
    let (mock, d, mut rx) = setup(MockSoundcraftOptions::default()).await;
    until(|| mock.client_count() == 1).await;
    until(|| mock.alive_count() >= 3).await;
    mock.surface_set("i.5.mute", "1");
    let e = wait_for(
        &mut rx,
        |e| matches!(e, DriverEvent::ValueChanged { path, value: Value::Bool(true), .. } if path == "ch/06/mute"),
    )
    .await;
    let DriverEvent::ValueChanged { value, source, .. } = e else {
        unreachable!()
    };
    assert_eq!(value, Value::Bool(true));
    assert_eq!(source, Source::Device);
    mock.surface_set("i.5.name", "Snare");
    wait_for(&mut rx, |e| matches!(e, DriverEvent::TreeChanged)).await;
    assert_eq!(d.tree().param("ch/06/fader").unwrap().name, "Snare fader");
}

#[tokio::test]
async fn unplug_is_noticed_and_recovered_and_meters_are_not_offered() {
    let (mock, d, mut rx) = setup(MockSoundcraftOptions::default()).await;
    assert!(!d.capabilities().meters);
    assert!(d.meters(MeterRequest::Start(vec![])).await.is_err());
    mock.set_online(false);
    wait_for(&mut rx, |e| matches!(e, DriverEvent::Health(Health::Lost))).await;
    mock.surface_set("i.0.mute", "1");
    mock.set_online(true);
    wait_for(&mut rx, |e| matches!(e, DriverEvent::Health(Health::Connected))).await;
    until(|| mock.client_count() == 1).await;
    // The new connection's dump carries what changed while the mixer was away.
    until(|| d.value("ch/01/mute") == Some(Value::Bool(true))).await;
}
