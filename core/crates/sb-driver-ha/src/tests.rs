// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

use std::time::Duration;

use sb_driver_api::{DeviceConfig, Driver, DriverEvent};
use sb_model::Value;
use serde_json::json;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::fake::FakeHa;
use crate::*;

fn states() -> Vec<Json> {
    vec![
        json!({"entity_id": "light.stage_wash", "state": "off", "attributes": {"friendly_name": "Stage wash", "brightness": null, "supported_color_modes": ["brightness"]}}),
        json!({"entity_id": "switch.projector", "state": "on", "attributes": {"friendly_name": "Projector"}}),
        json!({"entity_id": "scene.service_start", "state": "unknown", "attributes": {"friendly_name": "Service start"}}),
    ]
}

async fn connected(ha: &FakeHa, token: &str) -> (HaDriver, UnboundedReceiver<DriverEvent>) {
    let mut d = HaDriver::new(HaOptions::new(token));
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    d.connect(
        &DeviceConfig {
            device_id: "home".into(),
            address: ha.addr(),
            max_messages_per_second: None,
        },
        tx,
    )
    .await
    .unwrap();
    (d, rx)
}

async fn value_event(rx: &mut UnboundedReceiver<DriverEvent>, path: &str) -> Value {
    loop {
        let e = tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .expect("an event in time")
            .unwrap();
        if let DriverEvent::ValueChanged { path: p, value, .. } = e
            && p == path
        {
            return value;
        }
    }
}

#[tokio::test]
async fn reads_states_sets_through_services_and_follows_changes() {
    let ha = FakeHa::start("secret", states()).await.unwrap();
    let (d, mut rx) = connected(&ha, "secret").await;
    let t = d.tree();
    assert_eq!(t.group("light/stage_wash").unwrap().name, "Stage wash");
    assert_eq!(d.value("light/stage_wash/brightness"), Some(Value::Number(0.0)));
    assert_eq!(d.value("switch/projector/on"), Some(Value::Bool(true)));

    d.set("light/stage_wash/brightness", Value::Number(40.0)).await.unwrap();
    assert_eq!(
        value_event(&mut rx, "light/stage_wash/brightness").await,
        Value::Number(40.0)
    );
    assert_eq!(d.value("light/stage_wash/on"), Some(Value::Bool(true)));
    assert_eq!(ha.calls()[0]["service_data"]["brightness_pct"], json!(40.0));

    // Someone turns the projector off in Home Assistant.
    ha.set_state(
        json!({"entity_id": "switch.projector", "state": "off", "attributes": {"friendly_name": "Projector"}}),
    );
    assert_eq!(value_event(&mut rx, "switch/projector/on").await, Value::Bool(false));

    d.trigger("scene/service_start/activate").await.unwrap();
    assert_eq!(ha.calls().last().unwrap()["domain"], "scene");

    // A new entity appears: the tree is rebuilt.
    ha.set_state(json!({"entity_id": "input_boolean.live", "state": "off", "attributes": {"friendly_name": "Live"}}));
    loop {
        let e = tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .unwrap()
            .unwrap();
        if e == DriverEvent::TreeChanged {
            break;
        }
    }
    assert_eq!(d.tree().group("input_boolean/live").unwrap().name, "Live");
}

#[tokio::test]
async fn a_wrong_token_is_explained() {
    let ha = FakeHa::start("secret", states()).await.unwrap();
    let mut d = HaDriver::new(HaOptions::new("wrong"));
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let e = d
        .connect(
            &DeviceConfig {
                device_id: "home".into(),
                address: ha.addr(),
                max_messages_per_second: None,
            },
            tx,
        )
        .await
        .unwrap_err();
    assert!(e.to_string().contains("refused the access token"), "{e}");
}

#[tokio::test]
async fn read_only_and_failed_calls_are_refused_with_reasons() {
    let mut s = states();
    s.push(json!({"entity_id": "sensor.hall", "state": "20", "attributes": {"unit_of_measurement": "°C"}}));
    let ha = FakeHa::start("t", s).await.unwrap();
    let (d, _rx) = connected(&ha, "t").await;
    assert_eq!(d.value("sensor/hall/value"), Some(Value::Text("20 °C".into())));
    assert!(matches!(
        d.set("sensor/hall/value", Value::Text("1".into())).await,
        Err(DriverError::ReadOnly(_))
    ));
    assert!(d.set("switch/projector/on", Value::Number(1.0)).await.is_err());
}
