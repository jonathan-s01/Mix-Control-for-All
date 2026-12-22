// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! A hardware-protocol device over TCP: descriptor in, touch previews to the announcer, the
//! console fader follows, and the motor moves to the console's value.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sb_driver_api::DeviceConfig;
use sb_driver_mock::{MockX32, MockX32Options};
use sb_driver_x32::X32Driver;
use sb_engine::Engine;
use sb_hardware::{
    BlockDesc, ControlDesc, ControlType, Decoder, Descriptor, Device, Host, PROTOCOL_VERSION, WireInput, WireOut,
    encode,
};
use sb_server::{ClientStore, Server};
use sb_surface::{Announcer, BankConfig, ProfileConfig, SurfaceConfig};
use sb_sync::Caps;
use sb_sync::client::{ClientEvent, ClientOptions, Handshake, Ready, SyncClient};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn rig() -> (MockX32, Arc<Server>, String, Arc<Mutex<Vec<String>>>) {
    let mock = MockX32::start(MockX32Options {
        demo_names: true,
        ..Default::default()
    })
    .await
    .unwrap();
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
    let codes = Arc::new(Mutex::new(Vec::new()));
    let c = codes.clone();
    let server = Server::new(
        engine,
        ClientStore::in_memory(),
        "Test server",
        Arc::new(move |_: &str, code: &str| c.lock().unwrap().push(code.to_string())),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(server.clone().serve(listener));
    (mock, server, url, codes)
}

async fn paired(url: &str, codes: &Mutex<Vec<String>>, id: &str) -> Ready {
    let o = ClientOptions {
        url: url.into(),
        client_id: id.into(),
        device_name: id.into(),
        token: None,
        caps: Caps::default(),
    };
    let Handshake::NeedsPairing(p) = SyncClient::connect(o).await.unwrap() else {
        panic!()
    };
    let code = codes.lock().unwrap().last().cloned().unwrap();
    p.pair(&code).await.ok().unwrap()
}

async fn said(r: &mut Ready, want: &str) {
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut heard = Vec::new();
    while Instant::now() < deadline {
        if let Ok(Some(ClientEvent::Announce(a))) =
            tokio::time::timeout(Duration::from_millis(100), r.events.recv()).await
        {
            if a.text == want {
                return;
            }
            heard.push(a.text);
        }
    }
    panic!("never heard {want:?}; heard {heard:?}");
}

#[allow(dead_code)]
fn heard_anything(r: &mut Ready) -> Vec<String> {
    let mut v = Vec::new();
    while let Ok(e) = r.events.try_recv() {
        if let ClientEvent::Announce(a) = e {
            v.push(a.text);
        }
    }
    v
}

/// The next message the server sends the device.
async fn next_host(dev: &mut tokio::net::TcpStream, dec: &mut Decoder, buf: &mut [u8]) -> Host {
    loop {
        let n = tokio::time::timeout(Duration::from_secs(5), dev.read(buf))
            .await
            .unwrap()
            .unwrap();
        assert!(n > 0, "the server closed the connection");
        if let Some(Ok(m)) = dec.push::<Host>(&buf[..n]).into_iter().next() {
            return m;
        }
    }
}

fn descriptor() -> Descriptor {
    let c = |id: &str, kind| ControlDesc {
        id: id.into(),
        kind,
        touch: true,
        feedback: true,
        display: false,
        place: None,
    };
    Descriptor {
        version: PROTOCOL_VERSION,
        model: "Test column".into(),
        firmware: "0".into(),
        columns: vec![vec![BlockDesc {
            serial: "S1".into(),
            name: "faders".into(),
            controls: vec![c("f1", ControlType::Fader), c("f2", ControlType::Fader)],
        }]],
    }
}

#[tokio::test]
async fn a_hardware_device_connects_previews_and_moves_the_console() {
    let (mock, server, url, codes) = rig().await;
    let mut ipad = paired(&url, &codes, "ipad").await;
    let template = SurfaceConfig {
        id: "col".into(),
        name: "Column".into(),
        profile: ProfileConfig::Hardware { controls: vec![] },
        port: None,
        device: "x32-main".into(),
        announcer: Announcer::Client("ipad".into()),
        bank: BankConfig::default(),
        layers: vec![],
        preview_modifier: None,
        publish: None,
        follow: None,
        feedback: vec![],
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let s2 = server.clone();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(sb_server::hardware::serve(s2.clone(), template.clone(), stream));
        }
    });
    let mut dec = Decoder::new();
    let mut buf = [0u8; 1024];
    let mut dev = tokio::net::TcpStream::connect(addr).await.unwrap();
    let hello = |token: Option<String>| {
        encode(&Device::Hello {
            descriptor: descriptor(),
            token,
        })
        .unwrap()
    };
    dev.write_all(&hello(None)).await.unwrap();
    // Not paired: asked for a code, and anything else it sends counts for nothing.
    assert!(matches!(
        next_host(&mut dev, &mut dec, &mut buf).await,
        Host::PairRequired { .. }
    ));
    dev.write_all(
        &encode(&Device::Event {
            control: "c1b1.f1".into(),
            input: WireInput::Touch,
        })
        .unwrap(),
    )
    .await
    .unwrap();
    let wrong = encode(&Device::Pair { code: "000000".into() }).unwrap();
    dev.write_all(&wrong).await.unwrap();
    let code = codes.lock().unwrap().last().cloned().unwrap();
    dev.write_all(&encode(&Device::Pair { code }).unwrap()).await.unwrap();
    let Host::Paired { .. } = next_host(&mut dev, &mut dec, &mut buf).await else {
        panic!("not paired")
    };
    said(&mut ipad, "Column ready. Channels. Channels 1 to 2").await;
    // The touch sent before pairing did not preview anything.
    assert!(!heard_anything(&mut ipad).iter().any(|t| t.contains("Vocal")));
    // The motor of the first fader goes to channel 1's level.
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut got_motor = false;
    while !got_motor && Instant::now() < deadline {
        if let Ok(Ok(n)) = tokio::time::timeout(Duration::from_millis(200), dev.read(&mut buf)).await {
            for m in dec.push::<Host>(&buf[..n]).into_iter().flatten() {
                if let Host::Feedback {
                    control,
                    out: WireOut::Position { .. },
                } = m
                {
                    got_motor |= control == "c1b1.f1";
                }
            }
        }
    }
    assert!(got_motor, "the first fader never got its position");
    // Touch the second fader: channel 2 is spoken and nothing changes.
    dev.write_all(
        &encode(&Device::Event {
            control: "c1b1.f2".into(),
            input: WireInput::Touch,
        })
        .unwrap(),
    )
    .await
    .unwrap();
    said(&mut ipad, "Column 1, block 1, fader 2, Vocal 2, 0 dB").await;
    dev.write_all(
        &encode(&Device::Event {
            control: "c1b1.f2".into(),
            input: WireInput::Position { v: 0.5 },
        })
        .unwrap(),
    )
    .await
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let v = mock.get("/ch/02/mix/fader").and_then(|a| a.first().cloned());
        if let Some(sb_driver_mock::x32::OscArg::Float(f)) = v
            && (f - 0.5).abs() < 0.05
        {
            break;
        }
        assert!(Instant::now() < deadline, "the console fader did not move: {v:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_paired_device_reconnects_with_its_token_and_a_forged_token_must_pair() {
    let (_mock, server, url, codes) = rig().await;
    let mut ipad = paired(&url, &codes, "ipad").await;
    let template = SurfaceConfig {
        id: "col".into(),
        name: "Column".into(),
        profile: ProfileConfig::Hardware { controls: vec![] },
        port: None,
        device: "x32-main".into(),
        announcer: Announcer::Client("ipad".into()),
        bank: BankConfig::default(),
        layers: vec![],
        preview_modifier: None,
        publish: None,
        follow: None,
        feedback: vec![],
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let s2 = server.clone();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(sb_server::hardware::serve(s2.clone(), template.clone(), stream));
        }
    });
    let hello = |token: Option<&str>| {
        encode(&Device::Hello {
            descriptor: descriptor(),
            token: token.map(String::from),
        })
        .unwrap()
    };
    // Pair once.
    let (mut dev, mut dec, mut buf) = (
        tokio::net::TcpStream::connect(addr).await.unwrap(),
        Decoder::new(),
        [0u8; 1024],
    );
    dev.write_all(&hello(None)).await.unwrap();
    assert!(matches!(
        next_host(&mut dev, &mut dec, &mut buf).await,
        Host::PairRequired { .. }
    ));
    let code = codes.lock().unwrap().last().cloned().unwrap();
    dev.write_all(&encode(&Device::Pair { code }).unwrap()).await.unwrap();
    let Host::Paired { token } = next_host(&mut dev, &mut dec, &mut buf).await else {
        panic!()
    };
    said(&mut ipad, "Column ready. Channels. Channels 1 to 2").await;
    drop(dev);
    // With the token it goes straight in.
    let (mut dev, mut dec, mut buf) = (
        tokio::net::TcpStream::connect(addr).await.unwrap(),
        Decoder::new(),
        [0u8; 1024],
    );
    dev.write_all(&hello(Some(&token))).await.unwrap();
    said(&mut ipad, "Column ready. Channels. Channels 1 to 2").await;
    drop(dev);
    // A made-up token is not enough.
    let (mut dev, mut dec2, mut buf2) = (
        tokio::net::TcpStream::connect(addr).await.unwrap(),
        Decoder::new(),
        [0u8; 1024],
    );
    dev.write_all(&hello(Some("not-a-real-token"))).await.unwrap();
    assert!(matches!(
        next_host(&mut dev, &mut dec2, &mut buf2).await,
        Host::PairRequired { .. }
    ));
    // Three wrong codes cut it off.
    let wrong = encode(&Device::Pair { code: "000000".into() }).unwrap();
    for _ in 0..3 {
        dev.write_all(&wrong).await.unwrap();
    }
    let Host::Refused { message } = next_host(&mut dev, &mut dec2, &mut buf2).await else {
        panic!()
    };
    assert!(message.contains("Too many wrong codes"), "{message}");
    let _ = (&mut dec, &mut buf);
}
