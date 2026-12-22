// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Whole-system snapshots against the mock X32: capture, plan, recall, scope and the file store.

use std::time::{Duration, Instant};

use sb_driver_api::DeviceConfig;
use sb_driver_mock::{MockX32, MockX32Options};
use sb_driver_x32::X32Driver;
use sb_engine::Engine;
use sb_model::{ParamId, Value};
use sb_snapshot::{Scope, Store, capture, plan, recall, summarize};

async fn rig() -> (MockX32, Engine) {
    let mock = MockX32::start(MockX32Options::default()).await.unwrap();
    let mut engine = Engine::new();
    let cfg = DeviceConfig {
        device_id: "x32-main".into(),
        address: mock.addr(),
        max_messages_per_second: Some(5000),
    };
    engine
        .add_device("Main X32", Box::new(X32Driver::default()), cfg)
        .await
        .unwrap();
    engine
        .driver("x32-main")
        .unwrap()
        .refresh(sb_driver_api::RefreshScope::All)
        .await
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while engine.values("x32-main").len() < 4489 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    (mock, engine)
}

fn id(p: &str) -> ParamId {
    ParamId::new("x32-main", p).unwrap()
}

#[tokio::test]
async fn capture_plan_and_recall_leave_dangerous_parameters_alone() {
    let (_mock, engine) = rig().await;
    let scope = Scope::default();
    let snap = capture(&engine, "Sunday service", 1, &scope);
    assert!(snap.values.contains_key("x32-main:ch/01/fader"));
    assert!(
        !snap.values.keys().any(|k| k.contains("meter")),
        "meters are never saved"
    );
    assert!(plan(&engine, &snap, &scope).is_empty());
    assert_eq!(summarize(&[]), "Nothing would change.");

    // Move a fader, mute a channel, and mute the main output.
    engine
        .set(&id("ch/01/fader"), Value::Number(-20.0), None)
        .await
        .unwrap();
    engine.set(&id("ch/02/mute"), Value::Bool(true), None).await.unwrap();
    let main = id("main/st/mute");
    let main_now = engine.value(&main).unwrap();
    let flipped = match &main_now {
        Value::Bool(b) => Value::Bool(!b),
        other => other.clone(),
    };
    // The main mute needs a second activation; do both so it really changes.
    if let Ok(sb_engine::Outcome::NeedsConfirm { token, .. }) = engine.set(&main, flipped.clone(), None).await {
        engine.set(&main, flipped, Some(&token)).await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(200)).await;

    let changes = plan(&engine, &snap, &scope);
    assert!(changes.iter().any(|c| c.id.path == "ch/01/fader"));
    assert!(changes.iter().any(|c| c.id.path == "ch/02/mute"));
    let said = summarize(&changes);
    assert!(said.contains("x32-main ch 2"), "{said}");

    let report = recall(&engine, &changes).await;
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert!(report.applied >= 2);
    assert_eq!(
        report.needs_confirm.len(),
        changes.iter().filter(|c| c.id.path == "main/st/mute").count()
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    let left = plan(&engine, &snap, &scope);
    assert!(left.iter().all(|c| c.id.path == "main/st/mute"), "{left:?}");
}

#[tokio::test]
async fn scope_limits_what_is_saved_and_recalled() {
    let (_mock, engine) = rig().await;
    let scope = Scope {
        prefixes: vec!["bus/".into()],
        ..Scope::default()
    };
    let snap = capture(&engine, "Buses", 1, &scope);
    assert!(!snap.values.is_empty());
    assert!(snap.values.keys().all(|k| k.starts_with("x32-main:bus/")));
    engine
        .set(&id("ch/01/fader"), Value::Number(-30.0), None)
        .await
        .unwrap();
    assert!(plan(&engine, &snap, &scope).is_empty());
    let other = Scope {
        devices: vec!["nothing".into()],
        ..Scope::default()
    };
    assert!(capture(&engine, "None", 1, &other).values.is_empty());
}

#[test]
fn store_saves_lists_loads_and_deletes_by_spoken_name() {
    let dir = std::env::temp_dir().join(format!("sb-snap-{}", std::process::id()));
    let store = Store::new(&dir);
    assert!(store.list().is_empty());
    let mut snap = sb_snapshot::Snapshot {
        name: "Sunday service!".into(),
        created_ms: 5,
        values: Default::default(),
    };
    snap.values.insert("x32-main:ch/01/fader".into(), Value::Number(-6.0));
    snap.values
        .insert("x32-main:ch/02/fader".into(), Value::Number(f64::NEG_INFINITY));
    store.save(&snap).unwrap();
    assert_eq!(store.list(), vec!["Sunday service!".to_string()]);
    assert_eq!(store.load("Sunday service!").unwrap(), snap);
    assert_eq!(
        store.load("nope").unwrap_err().to_string(),
        "There is no snapshot called nope."
    );
    store.delete("Sunday service!").unwrap();
    assert!(store.list().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}
