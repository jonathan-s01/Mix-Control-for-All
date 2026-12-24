// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Direct mode (spec 4.2 and milestone M4): the engine and a private server run inside the
//! app, so an iPad can control a console with no separate server. The app talks to that
//! server over loopback exactly as it talks to a real one, so the UI is the same.

use std::sync::Arc;

use sb_driver_api::Driver;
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
    /// Devices that could not be connected when several were asked for.
    problems: Vec<String>,
}

impl Drop for LocalCore {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn resolve(address: &str, default_port: u16) -> Result<std::net::SocketAddr, SwitchboardError> {
    let a = address.trim();
    if a.is_empty() {
        return Err(fail("Enter the console's address, for example 192.168.1.50."));
    }
    // A bare IPv6 address has colons but no port; a name or IPv4 address may carry a port after
    // its last colon. A bracketed IPv6 address may too.
    let with_port = if let Ok(ip) = a.parse::<std::net::IpAddr>() {
        match ip {
            std::net::IpAddr::V6(_) => format!("[{a}]:{default_port}"),
            std::net::IpAddr::V4(_) => format!("{a}:{default_port}"),
        }
    } else if (a.starts_with('[') && !a.contains("]:")) || !a.contains(':') {
        format!("{a}:{default_port}")
    } else {
        a.to_string()
    };
    tokio::net::lookup_host(&with_port)
        .await
        .ok()
        .and_then(|mut i| i.next())
        .ok_or_else(|| fail(format!("Could not find the address {a}.")))
}

/// The mixer families direct mode can drive. Only the X32 has a built-in demo console.
fn mixer_driver(kind: &str, model: &str) -> Result<(Box<dyn Driver>, u16, &'static str), SwitchboardError> {
    match kind.trim().to_lowercase().as_str() {
        "" | "x32" => Ok((Box::new(X32Driver::default()), X32_PORT, "X32")),
        "xair" => {
            let m = match model.trim().to_lowercase().as_str() {
                "" | "xr18" => sb_driver_x32::XAirModel::Xr18,
                "xr16" => sb_driver_x32::XAirModel::Xr16,
                "xr12" => sb_driver_x32::XAirModel::Xr12,
                other => return Err(fail(format!("Unknown X Air model {other}. Use xr12, xr16 or xr18."))),
            };
            Ok((
                Box::new(X32Driver::xair(sb_driver_x32::X32Options::default(), m)),
                10024,
                "X Air",
            ))
        }
        "wing" => Ok((
            Box::new(sb_driver_wing::WingDriver::default()),
            sb_driver_wing::DEFAULT_PORT,
            "WING",
        )),
        "sq" => Ok((
            Box::new(sb_driver_allenheath::SqDriver::default()),
            sb_driver_allenheath::DEFAULT_PORT,
            "SQ",
        )),
        "dlive" => Ok((
            Box::new(sb_driver_dlive::DliveDriver::default()),
            sb_driver_dlive::DEFAULT_PORT,
            "dLive",
        )),
        "soundcraft" => Ok((
            Box::new(sb_driver_soundcraft::SoundcraftDriver::default()),
            sb_driver_soundcraft::DEFAULT_PORT,
            "Soundcraft Ui",
        )),
        other => Err(fail(format!(
            "Unknown mixer type {other}. Use x32, xair, wing, sq, dlive or soundcraft."
        ))),
    }
}

async fn start(
    options: DirectOptions,
    mixer: String,
    model: String,
) -> Result<(SwitchboardClient, LocalCore), SwitchboardError> {
    let (driver, port, kind_name) = mixer_driver(&mixer, &model)?;
    if options.demo && !matches!(mixer.trim().to_lowercase().as_str(), "" | "x32") {
        return Err(fail("The built-in demo console only imitates an X32."));
    }
    let (address, mock, name) = if options.demo {
        let m = MockX32::start(MockX32Options {
            demo_names: true,
            ..Default::default()
        })
        .await
        .map_err(|e| fail(format!("Could not start the demo console. {e}")))?;
        (m.addr(), Some(m), "Demo X32")
    } else {
        (resolve(&options.console_address, port).await?, None, kind_name)
    };
    let mut engine = Engine::new();
    let cfg = DeviceConfig {
        device_id: DIRECT_DEVICE.into(),
        address,
        // The demo console runs inside the app, so it needs no pacing for the network.
        max_messages_per_second: mock.as_ref().map(|_| 5000),
    };
    engine
        .add_device(name, driver, cfg)
        .await
        .map_err(|e| fail(format!("Could not connect to the console. {e}")))?;
    if let Some(d) = engine.driver(DIRECT_DEVICE) {
        d.refresh(RefreshScope::All).await.map_err(|e| fail(e.to_string()))?;
    }
    serve_engine(engine, options, mock).await
}

/// Starts the private server around an engine whose devices are already connected, and
/// connects this app to it as the paired admin.
async fn serve_engine(
    engine: Engine,
    options: DirectOptions,
    mock: Option<MockX32>,
) -> Result<(SwitchboardClient, LocalCore), SwitchboardError> {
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
        problems: Vec::new(),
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
    let (client, core) = on_runtime(start(options, "x32".into(), String::new())).await??;
    *client.local.lock().unwrap() = Some(core);
    Ok(Arc::new(client))
}

/// Like `connect_direct`, but for any supported mixer. `mixer` is x32, xair, wing, sq, dlive or
/// soundcraft. `model` matters only for xair (xr12, xr16 or xr18) and may be empty.
/// The demo console is X32 only.
#[uniffi::export]
pub async fn connect_direct_mixer(
    options: DirectOptions,
    mixer: String,
    model: String,
) -> Result<Arc<SwitchboardClient>, SwitchboardError> {
    let (client, core) = on_runtime(start(options, mixer, model)).await??;
    *client.local.lock().unwrap() = Some(core);
    Ok(Arc::new(client))
}

/// The mixer types `connect_direct_mixer` accepts, in the order to offer them.
#[uniffi::export]
pub fn direct_mixer_types() -> Vec<String> {
    ["x32", "xair", "wing", "sq", "dlive", "soundcraft"]
        .map(String::from)
        .to_vec()
}

/// One device for `connect_direct_devices`. Mirrors an entry of the server's config.
#[derive(Debug, Clone, uniffi::Record)]
pub struct DirectDevice {
    /// Short ID: lowercase letters, digits and hyphens.
    pub id: String,
    /// Spoken name.
    pub name: String,
    /// Driver: x32, xair, wing, sq, dlive, soundcraft, aes70, osc, udp, tcp, http, mqtt,
    /// websocket, artnet, sacn, home_assistant or companion.
    pub driver: String,
    /// Address: a name or number, optionally with :port.
    pub address: String,
    /// Model, for drivers that come in sizes (xair).
    pub model: String,
    /// For the generic drivers: `builtin:` and a built-in profile's name, or the profile's JSON text.
    pub profile: String,
    /// Driver settings as JSON text, or empty.
    pub options_json: String,
    /// Controls (generic drivers) as JSON text, or empty.
    pub controls_json: String,
    /// A password or token, if the device needs one. Kept in memory only.
    pub secret: String,
}

fn entry_from(d: &DirectDevice) -> Result<(sb_config::DeviceEntry, Option<String>), String> {
    let a = d.address.trim();
    let (host, port) = match a.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') && p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty() => (
            h.to_string(),
            Some(
                p.parse::<u16>()
                    .map_err(|_| "the port is not a number up to 65535.".to_string())?,
            ),
        ),
        _ => (a.to_string(), None),
    };
    let json = |text: &str, what: &str| -> Result<Option<serde_json::Value>, String> {
        if text.trim().is_empty() {
            Ok(None)
        } else {
            serde_json::from_str(text)
                .map(Some)
                .map_err(|e| format!("its {what} are not valid JSON: {e}"))
        }
    };
    let (profile, inline) = match d.profile.trim() {
        "" => (None, None),
        p if p.starts_with("builtin:") => (Some(p.to_string()), None),
        p => (Some("inline-profile".to_string()), Some(p.to_string())),
    };
    let entry = serde_json::json!({
        "id": d.id, "driver": d.driver, "name": d.name,
        "host": if host.is_empty() { serde_json::Value::Null } else { host.into() },
        "port": port,
        "model": if d.model.trim().is_empty() { serde_json::Value::Null } else { d.model.trim().into() },
        "profile": profile,
        "options": json(&d.options_json, "options")?,
        "controls": json(&d.controls_json, "controls")?,
        "token_file": if d.secret.is_empty() { serde_json::Value::Null } else { "secret".into() },
    });
    let entry: sb_config::DeviceEntry = serde_json::from_value(entry).map_err(|e| e.to_string())?;
    Ok((entry, inline))
}

/// Builds the driver for one device and finds its address, off the main runtime thread
/// because a name lookup can block.
async fn make_driver(d: DirectDevice) -> Result<(Box<dyn Driver>, std::net::SocketAddr), String> {
    let (entry, inline) = entry_from(&d)?;
    let secret = d.secret.clone();
    tokio::task::spawn_blocking(move || {
        let read = |f: &str| -> std::io::Result<String> {
            match f {
                "secret" => Ok(secret.clone()),
                "inline-profile" => Ok(inline.clone().unwrap_or_default()),
                _ => Err(std::io::Error::other("files are not available in the app's own mode.")),
            }
        };
        sb_server::drivers::device_driver(&entry, std::path::Path::new(""), &read)
    })
    .await
    .map_err(|e| e.to_string())?
}

async fn start_devices(
    options: DirectOptions,
    devices: Vec<DirectDevice>,
) -> Result<(SwitchboardClient, LocalCore), SwitchboardError> {
    if devices.is_empty() {
        return Err(fail("Add at least one device."));
    }
    let mut engine = Engine::new();
    let mut problems = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for d in devices {
        let name = d.name.clone();
        if !seen.insert(d.id.clone()) {
            return Err(fail(format!("Two devices have the ID {}.", d.id)));
        }
        let (driver, address) = match make_driver(d.clone()).await {
            Ok(x) => x,
            Err(e) => {
                problems.push(format!("{name}: {e}"));
                continue;
            }
        };
        let cfg = DeviceConfig {
            device_id: d.id.clone(),
            address,
            max_messages_per_second: None,
        };
        if let Err(e) = engine.add_device(name.clone(), driver, cfg).await {
            problems.push(format!("{name}: {e}"));
            continue;
        }
        if let Some(drv) = engine.driver(&d.id) {
            let _ = drv.refresh(RefreshScope::All).await;
        }
    }
    if engine.devices().is_empty() {
        return Err(fail(format!("Could not connect to any device. {}", problems.join(" "))));
    }
    let (client, mut core) = serve_engine(engine, options, None).await?;
    core.problems = problems;
    Ok((client, core))
}

/// Connects straight to several devices of any type at once, with no separate server. A device
/// that cannot be reached is skipped and named by `direct_problems`; it fails only if none can
/// be reached. Devices are not retried: connect again to try the missing ones.
#[uniffi::export]
pub async fn connect_direct_devices(
    options: DirectOptions,
    devices: Vec<DirectDevice>,
) -> Result<Arc<SwitchboardClient>, SwitchboardError> {
    let (client, core) = on_runtime(start_devices(options, devices)).await??;
    *client.local.lock().unwrap() = Some(core);
    Ok(Arc::new(client))
}

/// The driver names `connect_direct_devices` accepts, in the order to offer them.
#[uniffi::export]
pub fn direct_driver_types() -> Vec<String> {
    [
        "x32",
        "xair",
        "wing",
        "sq",
        "dlive",
        "soundcraft",
        "aes70",
        "osc",
        "udp",
        "tcp",
        "http",
        "mqtt",
        "websocket",
        "artnet",
        "sacn",
        "home_assistant",
        "companion",
    ]
    .map(String::from)
    .to_vec()
}

/// The names of the built-in profiles for the generic drivers, each used as `builtin:` and the name.
#[uniffi::export]
pub fn direct_builtin_profiles() -> Vec<String> {
    sb_driver_generic::profile::BUILTIN
        .iter()
        .map(|(n, _)| n.to_string())
        .collect()
}

/// The settings a built-in or pasted profile sets for the device as a whole, as JSON text, so
/// the app can show what a device inherits. Empty if the profile sets none or cannot be read.
/// `profile` is `builtin:` and a name, or the profile's own JSON text.
#[uniffi::export]
pub fn direct_profile_options(profile: String) -> String {
    let p = match profile.trim().strip_prefix("builtin:") {
        Some(name) => sb_driver_generic::profile::Profile::builtin(name).and_then(Result::ok),
        None => sb_driver_generic::profile::Profile::parse(&profile).ok(),
    };
    match p.map(|p| p.options) {
        Some(o) if o.as_object().is_some_and(|m| !m.is_empty()) => o.to_string(),
        _ => String::new(),
    }
}

#[uniffi::export]
impl SwitchboardClient {
    /// Devices that could not be connected when `connect_direct_devices` started, each as a
    /// sentence with the device's name. Empty if all connected or this is not direct mode.
    pub fn direct_problems(&self) -> Vec<String> {
        self.local
            .lock()
            .unwrap()
            .as_ref()
            .map(|l| l.problems.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn addresses_get_the_drivers_port_not_the_x32_one() {
        assert_eq!(super::resolve("::1", 1234).await.unwrap().port(), 1234);
        assert_eq!(super::resolve("[::1]", 1234).await.unwrap().port(), 1234);
        assert_eq!(super::resolve("[::1]:99", 1234).await.unwrap().port(), 99);
        assert_eq!(super::resolve("127.0.0.1", 1234).await.unwrap().port(), 1234);
        assert_eq!(super::resolve("127.0.0.1:99", 1234).await.unwrap().port(), 99);
    }

    use std::time::Duration;

    use sb_driver_aes70::Kind;
    use sb_driver_aes70::fake::{FakeAes70, FakeObject};

    use super::*;
    use crate::RUNTIME;

    fn options() -> DirectOptions {
        DirectOptions {
            console_address: String::new(),
            demo: false,
            device_name: "Test iPad".into(),
            screen_reader_active: false,
        }
    }

    fn device(id: &str, driver: &str, address: &str) -> DirectDevice {
        DirectDevice {
            id: id.into(),
            name: format!("Device {id}"),
            driver: driver.into(),
            address: address.into(),
            model: String::new(),
            profile: String::new(),
            options_json: String::new(),
            controls_json: String::new(),
            secret: String::new(),
        }
    }

    #[test]
    fn several_devices_of_different_kinds_run_at_once_and_a_dead_one_is_named() {
        RUNTIME.block_on(async {
            let aes = FakeAes70::start(vec![FakeObject::new(200, Kind::Gain, "Front gain")], vec![])
                .await
                .unwrap();
            let udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let dead = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let dead_addr = dead.local_addr().unwrap().to_string();
            drop(dead);

            let mut osc = device("lights", "osc", &udp.local_addr().unwrap().to_string());
            osc.controls_json = r#"[{"id":"go","name":"Go","kind":"trigger","send":"/go"}]"#.into();
            let mut proj = device("projector", "tcp", &dead_addr);
            proj.profile = "builtin:pjlink-projector".into();
            let mut qlab = device("qlab", "osc", &udp.local_addr().unwrap().to_string());
            qlab.profile = "builtin:qlab".into();
            let devices = vec![device("stage-box", "aes70", &aes.addr().to_string()), osc, proj, qlab];

            let (client, core) = start_devices(options(), devices).await.unwrap();
            assert_eq!(core.problems.len(), 1, "{:?}", core.problems);
            assert!(core.problems[0].starts_with("Device projector:"), "{:?}", core.problems);
            let c = Arc::new(client);
            *c.local.lock().unwrap() = Some(core);
            let mut ids: Vec<String> = c.devices().into_iter().map(|d| d.id).collect();
            ids.sort();
            assert_eq!(ids, ["lights", "qlab", "stage-box"]);
            assert_eq!(c.direct_problems().len(), 1);
            tokio::time::sleep(Duration::from_millis(50)).await;
        });
    }

    #[test]
    fn nothing_reachable_is_an_error_and_bad_input_is_named() {
        RUNTIME.block_on(async {
            assert!(start_devices(options(), vec![]).await.is_err());
            let mut bad = device("a", "osc", "127.0.0.1:9");
            bad.controls_json = "not json".into();
            let e = start_devices(options(), vec![bad]).await.err().unwrap();
            assert!(e.to_string().contains("not valid JSON"), "{e}");
            let dup = start_devices(
                options(),
                vec![device("a", "osc", "127.0.0.1:9"), device("a", "osc", "127.0.0.1:9")],
            )
            .await
            .err()
            .unwrap();
            assert!(dup.to_string().contains("Two devices"), "{dup}");
            let e = start_devices(options(), vec![device("a", "nonsense", "127.0.0.1:9")])
                .await
                .err()
                .unwrap();
            assert!(e.to_string().contains("not available"), "{e}");
        });
    }

    #[test]
    fn a_number_with_no_value_starts_from_the_end_of_its_range() {
        RUNTIME.block_on(async {
            let udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let mut osc = device("amp", "osc", &udp.local_addr().unwrap().to_string());
            osc.controls_json = r#"[
                {"id":"vol","name":"Volume","kind":"number","min":0,"max":10,"step":1,"send":"/vol"},
                {"id":"free","name":"Free","kind":"number","send":"/free"}]"#
                .into();
            let (client, core) = start_devices(options(), vec![osc]).await.unwrap();
            let c = Arc::new(client);
            *c.local.lock().unwrap() = Some(core);
            let paths: Vec<String> = c
                .control_pages("amp".into())
                .into_iter()
                .flat_map(|p| p.sections)
                .flat_map(|s| s.controls)
                .map(|x| x.path)
                .collect();
            let path = |name: &str| {
                paths
                    .iter()
                    .find(|p| p.ends_with(name))
                    .cloned()
                    .unwrap_or_else(|| panic!("{paths:?}"))
            };
            let up = c.adjust("amp".into(), path("vol"), 1, false).unwrap();
            assert_eq!(up, "No value yet. Starting from the lowest, 0.", "{up}");
            let again = c.adjust("amp".into(), path("vol"), 1, false).unwrap();
            assert_eq!(again, "", "once it has a value it steps normally");
            let none = c.adjust("amp".into(), path("free"), -1, false).unwrap();
            assert_eq!(none, "No value yet. Type a value first.");
        });
    }

    #[test]
    fn a_profiles_options_can_be_read_for_display() {
        let text = direct_profile_options("builtin:pjlink-projector".into());
        assert!(text.is_empty() || serde_json::from_str::<serde_json::Value>(&text).unwrap().is_object());
        assert!(direct_profile_options("builtin:nonsense".into()).is_empty());
        let inline = r#"{"name":"X","driver":"osc","options":{"poll_ms":500},"controls":[]}"#;
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&direct_profile_options(inline.into())).unwrap()["poll_ms"],
            500
        );
        assert!(direct_profile_options("not json".into()).is_empty());
    }

    #[test]
    fn driver_and_profile_lists_are_offered() {
        assert!(direct_driver_types().contains(&"aes70".to_string()));
        assert!(direct_builtin_profiles().contains(&"qlab".to_string()));
    }
}
