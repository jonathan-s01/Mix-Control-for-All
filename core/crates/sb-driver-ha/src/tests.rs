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

/// A fake Home Assistant with a home-made certificate for "ha.test", and that certificate's
/// file. `authority` marks it as an authority, as the usual openssl command does.
async fn encrypted(dir: &std::path::Path, authority: bool) -> (FakeHa, std::path::PathBuf) {
    use rustls::pki_types::PrivateKeyDer;
    let key = rcgen::KeyPair::generate().unwrap();
    let mut params = rcgen::CertificateParams::new(vec!["ha.test".into()]).unwrap();
    if authority {
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    }
    let cert = params.self_signed(&key).unwrap();
    let file = dir.join("cert.pem");
    std::fs::write(&file, cert.pem()).unwrap();
    let server = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone()],
            PrivateKeyDer::try_from(key.serialize_der()).unwrap(),
        )
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server));
    let ha = FakeHa::start_with("secret", states(), move |s| {
        let a = acceptor.clone();
        async move { a.accept(s).await.ok() }
    })
    .await
    .unwrap();
    (ha, file)
}

async fn try_tls(
    ha: &FakeHa,
    host: &str,
    cert_file: Option<&std::path::Path>,
) -> std::result::Result<HaDriver, String> {
    let mut opts = HaOptions::new("secret");
    opts.tls = Some(Tls {
        host: host.into(),
        cert_file: cert_file.map(Into::into),
    });
    let mut d = HaDriver::new(opts);
    let cfg = DeviceConfig {
        device_id: "home".into(),
        address: ha.addr(),
        max_messages_per_second: None,
    };
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    d.connect(&cfg, tx).await.map_err(|e| e.to_string())?;
    Ok(d)
}

#[tokio::test]
async fn an_encrypted_connection_works_with_a_home_made_certificate() {
    for authority in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let (ha, file) = encrypted(dir.path(), authority).await;
        let d = try_tls(&ha, "ha.test", Some(&file)).await.unwrap();
        d.set("switch/projector/on", Value::Bool(false)).await.unwrap();
        assert_eq!(ha.calls().len(), 1);
    }
}

#[tokio::test]
async fn a_certificate_that_is_not_trusted_is_refused_before_the_token_is_sent() {
    let dir = tempfile::tempdir().unwrap();
    let (ha, _) = encrypted(dir.path(), true).await;
    let e = try_tls(&ha, "ha.test", None).await.err().unwrap();
    assert!(
        e.contains("certificate is not trusted") && e.contains("cert_file"),
        "{e}"
    );
    // Someone else's certificate for the same name is no better.
    let other = tempfile::tempdir().unwrap();
    let (_other_ha, other_file) = encrypted(other.path(), true).await;
    let e = try_tls(&ha, "ha.test", Some(&other_file)).await.err().unwrap();
    assert!(e.contains("certificate is not trusted"), "{e}");
}

#[tokio::test]
async fn certificate_file_mistakes_are_explained() {
    let dir = tempfile::tempdir().unwrap();
    let (ha, _) = encrypted(dir.path(), true).await;
    let e = try_tls(&ha, "ha.test", Some(&dir.path().join("none.pem")))
        .await
        .err()
        .unwrap();
    assert!(e.contains("Could not read the certificate file"), "{e}");
    let empty = dir.path().join("empty.pem");
    std::fs::write(&empty, "hello").unwrap();
    let e = try_tls(&ha, "ha.test", Some(&empty)).await.err().unwrap();
    assert!(e.contains("no usable certificate"), "{e}");
}
