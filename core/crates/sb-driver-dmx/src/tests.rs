// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

use std::time::Duration;

use sb_driver_api::{DeviceConfig, Driver};
use sb_model::Value;
use tokio::net::UdpSocket;

use crate::*;

fn opts(protocol: Protocol) -> DmxOptions {
    DmxOptions {
        protocol,
        fixtures: vec![
            Fixture {
                id: "wash".into(),
                name: "Pulpit wash".into(),
                universe: 1,
                address: 10,
                channels: vec!["Dimmer".into(), "Red".into(), "Green".into(), "Blue".into()],
            },
            Fixture {
                id: "house".into(),
                name: "House lights".into(),
                universe: 1,
                address: 1,
                channels: vec!["Dimmer".into()],
            },
        ],
        multicast: false,
        source_name: "Switchboard test".into(),
    }
}

async fn frame_where(rx: &UdpSocket, offset: usize, want: impl Fn(&[u8]) -> bool) -> Vec<u8> {
    let mut buf = [0u8; 1024];
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let n = tokio::time::timeout_at(deadline, rx.recv(&mut buf))
            .await
            .expect("a frame in time")
            .unwrap();
        let data = buf[offset..n].to_vec();
        if want(&data) {
            return data;
        }
    }
}

async fn start(protocol: Protocol) -> (DmxDriver, UdpSocket) {
    let rx = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut d = DmxDriver::new(opts(protocol));
    let (tx, _events) = tokio::sync::mpsc::unbounded_channel();
    std::mem::forget(_events);
    d.connect(
        &DeviceConfig {
            device_id: "lights".into(),
            address: rx.local_addr().unwrap(),
            max_messages_per_second: None,
        },
        tx,
    )
    .await
    .unwrap();
    (d, rx)
}

#[tokio::test]
async fn artnet_fixtures_master_and_blackout() {
    let (d, rx) = start(Protocol::Artnet).await;
    let tree = d.tree();
    assert_eq!(tree.param("fixture/wash/red").unwrap().name, "Pulpit wash red");
    assert_eq!(tree.group("fixture/wash").unwrap().name, "Pulpit wash");
    d.set("fixture/wash/dimmer", Value::Number(50.0)).await.unwrap();
    d.set("fixture/house/dimmer", Value::Number(100.0)).await.unwrap();
    let f = frame_where(&rx, 18, |f| f[9] == 128).await;
    assert_eq!(f[0], 255);
    d.set("master/level", Value::Number(50.0)).await.unwrap();
    frame_where(&rx, 18, |f| f[0] == 128 && f[9] == 64).await;
    d.set("master/blackout", Value::Bool(true)).await.unwrap();
    frame_where(&rx, 18, |f| f[0] == 0 && f[9] == 0).await;
    assert_eq!(d.value("fixture/house/dimmer"), Some(Value::Number(100.0)));
    assert!(d.set("fixture/wash/red", Value::Bool(true)).await.is_err());
}

#[tokio::test]
async fn sacn_sends_e131_with_keepalive() {
    let (d, rx) = start(Protocol::Sacn).await;
    d.set("fixture/wash/blue", Value::Number(100.0)).await.unwrap();
    let f = frame_where(&rx, 126, |f| f[12] == 255).await;
    assert_eq!(f.len(), 512);
    // Nothing changes, but frames keep coming.
    frame_where(&rx, 126, |f| f[12] == 255).await;
}

#[test]
fn bad_fixtures_are_explained() {
    let mut o = opts(Protocol::Artnet);
    o.fixtures[1].address = 12;
    assert_eq!(
        build(&o).unwrap_err(),
        "House lights and Pulpit wash both use universe 1 address 12."
    );
    let mut o = opts(Protocol::Sacn);
    o.fixtures[0].universe = 0;
    assert_eq!(build(&o).unwrap_err(), "Pulpit wash: sACN universes start at 1.");
    let mut o = opts(Protocol::Artnet);
    o.fixtures[0].address = 510;
    assert!(build(&o).unwrap_err().contains("must fit"));
}
