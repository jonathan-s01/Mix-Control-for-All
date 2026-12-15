// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Driver tests against the mock X32 (spec 7.5 and milestone M1).

use std::time::Duration;

use rosc::OscType;
use sb_driver_api::{DeviceConfig, Driver, DriverEvent, Health, MeterRequest, RefreshScope, Source};
use sb_driver_mock::{MockX32, MockX32Options};
use sb_driver_x32::{X32Driver, X32Options, fader_law};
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

async fn setup(mock_opts: MockX32Options) -> (MockX32, X32Driver, UnboundedReceiver<DriverEvent>) {
    let mock = MockX32::start(mock_opts).await.unwrap();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut d = X32Driver::new(fast());
    let cfg = DeviceConfig {
        device_id: "x32-main".into(),
        address: mock.addr(),
        max_messages_per_second: None,
    };
    d.connect(&cfg, tx).await.unwrap();
    (mock, d, rx)
}

/// Waits for an event matching `f`, up to two seconds.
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
async fn connects_reads_firmware_and_loads_everything() {
    let (_mock, d, _rx) = setup(MockX32Options {
        demo_names: true,
        ..Default::default()
    })
    .await;
    assert_eq!(d.info().unwrap().firmware, "4.13");
    d.refresh(RefreshScope::All).await.unwrap();
    let readable = d
        .tree()
        .params()
        .iter()
        .filter(|p| p.kind != ParamKind::Trigger)
        .count();
    assert!(d.wait_idle(Duration::from_millis(150), Duration::from_secs(5)).await);
    assert_eq!(d.loaded_count(), readable, "every v1 parameter loaded");
    assert_eq!(d.value("ch/01/fader"), Some(Value::Number(0.0)));
    assert_eq!(d.value("ch/01/mute"), Some(Value::Bool(false)));
    assert_eq!(d.value("ch/01/pan"), Some(Value::Number(0.0)));
    // Demo name flowed into the tree.
    assert_eq!(d.tree().param("ch/01/fader").unwrap().name, "Vocal 1 fader");
}

#[tokio::test]
async fn connect_fails_cleanly_when_nothing_answers() {
    let mock = MockX32::start(MockX32Options::default()).await.unwrap();
    mock.set_online(false);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut d = X32Driver::new(fast());
    let cfg = DeviceConfig {
        device_id: "x32-main".into(),
        address: mock.addr(),
        max_messages_per_second: None,
    };
    let err = d.connect(&cfg, tx).await.unwrap_err();
    assert!(err.to_string().contains("did not answer"));
}

#[tokio::test]
async fn sets_are_optimistic_and_reach_the_console() {
    let (mock, d, mut rx) = setup(MockX32Options::default()).await;
    d.set("ch/03/fader", Value::Number(-6.0)).await.unwrap();
    let e = wait_for(
        &mut rx,
        |e| matches!(e, DriverEvent::ValueChanged { path, .. } if path == "ch/03/fader"),
    )
    .await;
    let DriverEvent::ValueChanged { value, source, .. } = e else {
        unreachable!()
    };
    assert_eq!(source, Source::Local);
    let snapped = value.as_number().unwrap();
    assert!((snapped + 6.0).abs() < 0.05);
    let wire = fader_law::db_to_wire(-6.0);
    until(|| mock.get("/ch/03/mix/fader") == Some(vec![OscType::Float(wire)])).await;

    d.set("ch/03/mute", Value::Bool(true)).await.unwrap();
    until(|| mock.get("/ch/03/mix/on") == Some(vec![OscType::Int(0)])).await;

    d.set("ch/03/name", Value::Text("Lead vocal".into())).await.unwrap();
    wait_for(&mut rx, |e| matches!(e, DriverEvent::TreeChanged)).await;
    assert_eq!(d.tree().param("ch/03/mute").unwrap().name, "Lead vocal mute");

    let err = d.set("scene/001/name", Value::Text("x".into())).await.unwrap_err();
    assert!(err.to_string().contains("read only"));
    assert!(d.set("ch/03/mute", Value::Number(1.0)).await.is_err());
}

#[tokio::test]
async fn remote_changes_arrive_and_xremote_stays_alive() {
    let opts = MockX32Options {
        xremote_ttl: Duration::from_millis(500),
        ..Default::default()
    };
    let (mock, d, mut rx) = setup(opts).await;
    // Longer than several subscription lifetimes: the driver must keep renewing.
    sleep(Duration::from_millis(1500)).await;
    assert_eq!(mock.subscriber_count(), 1);
    mock.surface_set("/bus/04/mix/on", vec![OscType::Int(0)]).await;
    let e = wait_for(
        &mut rx,
        |e| matches!(e, DriverEvent::ValueChanged { path, .. } if path == "bus/04/mute"),
    )
    .await;
    assert_eq!(
        e,
        DriverEvent::ValueChanged {
            path: "bus/04/mute".into(),
            value: Value::Bool(true),
            source: Source::Device
        }
    );
    assert_eq!(d.value("bus/04/mute"), Some(Value::Bool(true)));
}

#[tokio::test]
async fn rapid_sets_coalesce_and_latest_wins() {
    let mock = MockX32::start(MockX32Options::default()).await.unwrap();
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut d = X32Driver::new(X32Options {
        max_messages_per_second: 50,
        ..fast()
    });
    let cfg = DeviceConfig {
        device_id: "x32-main".into(),
        address: mock.addr(),
        max_messages_per_second: None,
    };
    d.connect(&cfg, tx).await.unwrap();
    for i in 0..100 {
        d.set("ch/01/fader", Value::Number(-40.0 + f64::from(i) * 0.4))
            .await
            .unwrap();
    }
    let last = fader_law::db_to_wire(-40.0 + 99.0 * 0.4);
    until(|| mock.get("/ch/01/mix/fader") == Some(vec![OscType::Float(last)])).await;
    let sent = mock.received().iter().filter(|m| m.addr == "/ch/01/mix/fader").count();
    assert!(sent < 10, "expected coalescing, console got {sent} fader messages");
}

#[tokio::test]
async fn reconnects_after_unplug_and_refreshes() {
    let (mock, d, mut rx) = setup(MockX32Options::default()).await;
    d.refresh(RefreshScope::All).await.unwrap();
    d.wait_idle(Duration::from_millis(100), Duration::from_secs(5)).await;

    mock.set_online(false);
    wait_for(&mut rx, |e| *e == DriverEvent::Health(Health::Lost)).await;
    assert_eq!(d.health(), Some(Health::Lost));
    // Changed on the console while we were away.
    mock.surface_set("/ch/10/mix/on", vec![OscType::Int(0)]).await;

    mock.set_online(true);
    wait_for(&mut rx, |e| *e == DriverEvent::Health(Health::Connected)).await;
    until(|| d.value("ch/10/mute") == Some(Value::Bool(true))).await;
    // The subscription is back, so new remote changes arrive.
    until(|| mock.subscriber_count() == 1).await;
    mock.surface_set("/ch/11/mix/on", vec![OscType::Int(0)]).await;
    until(|| d.value("ch/11/mute") == Some(Value::Bool(true))).await;
}

#[tokio::test]
async fn scene_recall_sends_goscene() {
    let (mock, d, _rx) = setup(MockX32Options::default()).await;
    d.trigger("scene/007/recall").await.unwrap();
    until(|| mock.recalled_scenes() == vec![7]).await;
    assert!(d.trigger("ch/01/fader").await.is_err());
}

#[tokio::test]
async fn survives_packet_loss() {
    let (mock, d, _rx) = setup(MockX32Options::default()).await;
    mock.set_drop_every(5);
    d.refresh(RefreshScope::Prefix("ch".into())).await.unwrap();
    d.wait_idle(Duration::from_millis(150), Duration::from_secs(5)).await;
    let first = d.loaded_count();
    assert!(first > 0);
    // A second pass fills in what was lost.
    d.refresh(RefreshScope::Prefix("ch".into())).await.unwrap();
    d.wait_idle(Duration::from_millis(150), Duration::from_secs(5)).await;
    assert!(d.loaded_count() > first);
}

#[tokio::test]
async fn sets_jump_ahead_of_a_full_refresh() {
    let mock = MockX32::start(MockX32Options::default()).await.unwrap();
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut d = X32Driver::new(X32Options {
        max_messages_per_second: 300,
        ..fast()
    });
    let cfg = DeviceConfig {
        device_id: "x32-main".into(),
        address: mock.addr(),
        max_messages_per_second: None,
    };
    d.connect(&cfg, tx).await.unwrap();
    // About 7 seconds of queries at 300 per second.
    d.refresh(RefreshScope::All).await.unwrap();
    sleep(Duration::from_millis(50)).await;
    let started = Instant::now();
    d.set("ch/09/mute", Value::Bool(true)).await.unwrap();
    until(|| mock.get("/ch/09/mix/on") == Some(vec![OscType::Int(0)])).await;
    assert!(
        started.elapsed() < Duration::from_millis(100),
        "set waited {:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn meters_stream_while_requested_and_renew() {
    let (mock, d, mut rx) = setup(MockX32Options {
        demo_names: true,
        meter_ttl: Duration::from_millis(400),
        meter_interval: Duration::from_millis(20),
        ..Default::default()
    })
    .await;
    assert!(d.capabilities().meters);
    d.meters(MeterRequest::Start(vec!["ch/".into()])).await.unwrap();
    // Past the mock's 400 ms stream time: renewal (every 300 ms) keeps frames coming.
    sleep(Duration::from_millis(900)).await;
    while rx.try_recv().is_ok() {}
    let frame = timeout(Duration::from_secs(1), async {
        loop {
            if let Some(DriverEvent::MeterFrame(f)) = rx.recv().await {
                return f;
            }
        }
    })
    .await
    .expect("meter frames keep arriving");
    assert_eq!(frame.len(), 32, "only input channels were asked for");
    assert_eq!(frame[0].0, "ch/01");
    assert!((frame[0].1.unwrap() + 18.06).abs() < 0.05);
    assert_eq!(frame[2].1, None);

    mock.set_meter(70, 0.5);
    mock.set_meter(71, 1.0);
    d.meters(MeterRequest::Start(vec!["main/".into()])).await.unwrap();
    let frame = timeout(Duration::from_secs(1), async {
        loop {
            if let Some(DriverEvent::MeterFrame(f)) = rx.recv().await
                && f[0].0 == "main/st"
            {
                return f;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(frame.len(), 2, "main stereo is one entry, then mono");
    assert!(frame[0].1.unwrap().abs() < 1e-6, "louder side of the pair");

    d.meters(MeterRequest::Stop).await.unwrap();
    sleep(Duration::from_millis(600)).await;
    while rx.try_recv().is_ok() {}
    sleep(Duration::from_millis(200)).await;
    let mut late = 0;
    while let Ok(e) = rx.try_recv() {
        if matches!(e, DriverEvent::MeterFrame(_)) {
            late += 1;
        }
    }
    assert_eq!(late, 0, "no frames after stop and expiry");
}

#[tokio::test]
async fn channel_strip_reads_and_sets_with_mock() {
    let (mock, d, _rx) = setup(MockX32Options::default()).await;
    d.refresh(RefreshScope::All).await.unwrap();
    assert!(d.wait_idle(Duration::from_millis(150), Duration::from_secs(10)).await);
    let readable = d
        .tree()
        .params()
        .iter()
        .filter(|p| p.kind != ParamKind::Trigger)
        .count();
    assert_eq!(d.loaded_count(), readable, "every channel strip parameter loaded");
    // Defaults read back in display units.
    assert_eq!(d.value("ch/01/trim"), Some(Value::Number(0.0)));
    assert_eq!(d.value("ch/01/dyn/ratio"), Some(Value::Enum("4".into())));
    // Set a compressor threshold, an EQ frequency and the preamp gain.
    d.set("ch/01/dyn/thr", Value::Number(-20.0)).await.unwrap();
    d.set("ch/01/eq/2/f", Value::Number(1000.0)).await.unwrap();
    d.set("ch/01/gain", Value::Number(30.0)).await.unwrap();
    d.set("ch/01/eq/1/type", Value::Enum("hcut".into())).await.unwrap();
    d.set("ch/01/gate/on", Value::Bool(true)).await.unwrap();
    until(|| {
        mock.get("/ch/01/dyn/thr")
            .is_some_and(|a| a == vec![OscType::Float(2.0 / 3.0)])
    })
    .await;
    until(|| mock.get("/headamp/000/gain") == Some(vec![OscType::Float((42.0f64 / 72.0) as f32)])).await;
    until(|| mock.get("/ch/01/eq/1/type") == Some(vec![OscType::Int(5)])).await;
    until(|| mock.get("/ch/01/gate/on") == Some(vec![OscType::Int(1)])).await;
    assert_eq!(d.value("ch/01/dyn/thr"), Some(Value::Number(-20.0)));
    let Some(Value::Number(f)) = d.value("ch/01/eq/2/f") else {
        panic!()
    };
    assert!((f - 1000.0).abs() < 5.0, "{f}");
    // Spoken names read well.
    let t = d.tree();
    assert_eq!(t.param("ch/01/dyn/thr").unwrap().name, "Channel 1 compressor threshold");
    assert_eq!(t.param("ch/01/eq/2/f").unwrap().name, "Channel 1 EQ band 2 frequency");
    assert_eq!(t.param("ch/01/hpf/freq").unwrap().name, "Channel 1 high-pass frequency");
    assert_eq!(t.param("ch/01/phantom").unwrap().dangerous, sb_model::Danger::Confirm);
    assert!(t.param("bus/01/eq/6/g").is_some() && t.param("bus/01/gate/on").is_none());
}
