// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Direct mode (spec 4.2 and milestone M4): the engine and a private server run inside the
//! app, so an iPad can control a console with no separate server. The app talks to that
//! server over loopback exactly as it talks to a real one, so the UI is the same.

use std::sync::Arc;

use sb_driver_api::{DeviceConfig, RefreshScope};
use sb_driver_mock::{MockX32, MockX32Options};
use sb_driver_x32::X32Driver;
use sb_engine::Engine;
use sb_server::{ClientStore, Server};
use sb_sync::Caps;
use sb_sync::client::{ClientOptions, Handshake, SyncClient};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use crate::{SwitchboardClient, SwitchboardError, fail, on_runtime};

/// The X32's OSC port.
pub const X32_PORT: u16 = 10023;
/// Device ID used in direct mode.
pub const DIRECT_DEVICE: &str = "x32-main";

/// How to connect straight to a console.
#[derive(Debug, Clone, uniffi::Record)]
pub struct DirectOptions {
    /// The console's address, for example 192.168.1.50, or host:port.
    pub console_address: String,
    /// Use a built-in fake console instead, to try the app without hardware.
    pub demo: bool,
    /// This device's name, for example "Jonathan's iPad".
    pub device_name: String,
    /// Screen reader running.
    pub screen_reader_active: bool,
}

/// What keeps a direct-mode core alive. Dropping it stops the server and console link.
pub(crate) struct LocalCore {
    task: JoinHandle<()>,
    pub(crate) server: Arc<Server>,
    _mock: Option<MockX32>,
}

impl Drop for LocalCore {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn resolve(address: &str) -> Result<std::net::SocketAddr, SwitchboardError> {
    let a = address.trim();
    if a.is_empty() {
        return Err(fail("Enter the console's address, for example 192.168.1.50."));
    }
    let with_port = if a.parse::<std::net::IpAddr>().is_ok() || !a.contains(':') {
        if a.contains(':') {
            format!("[{a}]:{X32_PORT}")
        } else {
            format!("{a}:{X32_PORT}")
        }
    } else {
        a.to_string()
    };
    tokio::net::lookup_host(&with_port)
        .await
        .ok()
        .and_then(|mut i| i.next())
        .ok_or_else(|| fail(format!("Could not find the address {a}.")))
}

async fn start(options: DirectOptions) -> Result<(SwitchboardClient, LocalCore), SwitchboardError> {
    let (address, mock, name) = if options.demo {
        let m = MockX32::start(MockX32Options {
            demo_names: true,
            ..Default::default()
        })
        .await
        .map_err(|e| fail(format!("Could not start the demo console. {e}")))?;
        (m.addr(), Some(m), "Demo X32")
    } else {
        (resolve(&options.console_address).await?, None, "X32")
    };
    let mut engine = Engine::new();
    let cfg = DeviceConfig {
        device_id: DIRECT_DEVICE.into(),
        address,
        // The demo console runs inside the app, so it needs no pacing for the network.
        max_messages_per_second: mock.as_ref().map(|_| 5000),
    };
    engine
        .add_device(name, Box::new(X32Driver::default()), cfg)
        .await
        .map_err(|e| fail(format!("Could not connect to the console. {e}")))?;
    if let Some(d) = engine.driver(DIRECT_DEVICE) {
        d.refresh(RefreshScope::All).await.map_err(|e| fail(e.to_string()))?;
    }
    // A private server: this app is its only client, paired in advance as admin.
    let mut store = ClientStore::in_memory();
    let client_id = "this-device";
    let (token, _) = store
        .pair(client_id, &options.device_name)
        .map_err(|e| fail(e.to_string()))?;
    let server = Server::new(engine, store, "this device", Arc::new(|_: &str, _: &str| {}));
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| fail(format!("Could not start the built-in server. {e}")))?;
    let url = format!("ws://{}", listener.local_addr().map_err(|e| fail(e.to_string()))?);
    let task = tokio::spawn(server.clone().serve(listener));
    let core = LocalCore {
        task,
        server,
        _mock: mock,
    };
    let opts = ClientOptions {
        url,
        client_id: client_id.into(),
        device_name: options.device_name,
        token: Some(token),
        caps: Caps {
            screen_reader_active: Some(options.screen_reader_active),
            tts_available: Some(true),
            platform: Some("direct".into()),
        },
    };
    match SyncClient::connect(opts).await {
        Ok(Handshake::Ready(r)) => Ok((SwitchboardClient::build(r), core)),
        Ok(Handshake::NeedsPairing(_)) => Err(fail("The built-in server asked for pairing. This is a bug.")),
        Err(e) => Err(fail(format!("Could not reach the built-in server. {e}"))),
    }
}

/// Connects straight to a console, or to a built-in demo console, with no separate server.
#[uniffi::export]
pub async fn connect_direct(options: DirectOptions) -> Result<Arc<SwitchboardClient>, SwitchboardError> {
    let (client, core) = on_runtime(start(options)).await??;
    *client.local.lock().unwrap() = Some(core);
    Ok(Arc::new(client))
}
