// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! sb-server: runs the core in server mode (spec 4.2).

use std::net::ToSocketAddrs;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, bail};
use clap::{Parser, Subcommand};
use sb_announce::{Announcement, Category, Priority, Target};
use sb_config::{Config, DeviceEntry};
use sb_driver_api::{DeviceConfig, RefreshScope};
use sb_driver_mock::{MockX32, MockX32Options};
use sb_driver_x32::X32Driver;
use sb_engine::Engine;
use sb_server::{ClientStore, Server};
use sb_sync::{DEFAULT_PORT, MDNS_SERVICE, PROTOCOL_VERSION, Role};

/// Switchboard server. Holds device connections and serves apps and sb over WebSocket.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// Folder for config.json, clients.json and backups.
    #[arg(long, default_value = "switchboard-data")]
    data_dir: PathBuf,
    /// Address and port to listen on.
    #[arg(long, default_value_t = format!("0.0.0.0:{DEFAULT_PORT}"))]
    listen: String,
    /// Name shown and spoken to users. Defaults to the computer's name.
    #[arg(long)]
    name: Option<String>,
    /// Add an X32 at this address to the config (saved), optionally with :PORT.
    #[arg(long)]
    x32: Option<String>,
    /// Start a built-in fake X32 for testing (not saved to the config).
    #[arg(long)]
    mock: bool,
    /// Use this fixed 6-digit pairing code. Only for automated tests on your own computer.
    #[arg(long, hide = true)]
    test_pairing_code: Option<String>,
    /// Speak surfaces whose announcer is "server" aloud on this computer with this command, for
    /// example "say" on a Mac or "espeak-ng --stdin" on Linux. The text goes to the command's
    /// standard input, or in place of {} if the command has it, as in "spd-say --wait {}".
    #[arg(long, value_name = "COMMAND")]
    speak_command: Option<String>,
    /// Do not advertise the server on the network with mDNS.
    #[arg(long)]
    no_mdns: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// List MIDI ports, to find the name to put in a surface's "port".
    MidiPorts,
    /// Print every MIDI message from a port, with its Mackie Control meaning, for checking a
    /// surface. With --probe, first sends test feedback: fader 1 to the middle, the strip 1
    /// mute light on, and "Hello" on the display.
    MidiMonitor {
        /// Part of the port name.
        port: String,
        /// How long to listen.
        #[arg(long, default_value_t = 120)]
        seconds: u64,
        /// Send test feedback first.
        #[arg(long)]
        probe: bool,
    },
    /// List Stream Decks with their serial numbers, to find what to put in a surface's "port"
    /// when there is more than one.
    Decks,
    /// Manage paired clients.
    Clients {
        #[command(subcommand)]
        action: ClientsAction,
    },
}

#[derive(Subcommand)]
enum ClientsAction {
    /// List paired clients, one per line.
    List,
    /// Remove a client. It must pair again to connect.
    Revoke {
        /// Client ID.
        client_id: String,
    },
    /// Rename a client.
    Rename {
        /// Client ID.
        client_id: String,
        /// New name.
        name: String,
    },
    /// Change a client's role: admin, operator or viewer.
    Role {
        /// Client ID.
        client_id: String,
        /// New role.
        role: String,
    },
}

fn role_name(r: Role) -> &'static str {
    match r {
        Role::Admin => "admin",
        Role::Operator => "operator",
        Role::Viewer => "viewer",
    }
}

fn clients_command(store: &mut ClientStore, action: ClientsAction) -> anyhow::Result<()> {
    match action {
        ClientsAction::List => {
            if store.list().is_empty() {
                println!("No clients are paired.");
            }
            for c in store.list() {
                println!("{}: {}, {}", c.client_id, c.name, role_name(c.role));
            }
        }
        ClientsAction::Revoke { client_id } => {
            if store.revoke(&client_id)? {
                println!("Revoked {client_id}.");
            } else {
                bail!("There is no client called {client_id}.");
            }
        }
        ClientsAction::Rename { client_id, name } => {
            if store.rename(&client_id, &name)? {
                println!("Renamed {client_id} to {name}.");
            } else {
                bail!("There is no client called {client_id}.");
            }
        }
        ClientsAction::Role { client_id, role } => {
            let r = match role.as_str() {
                "admin" => Role::Admin,
                "operator" => Role::Operator,
                "viewer" => Role::Viewer,
                _ => bail!("The role must be admin, operator or viewer."),
            };
            if store.set_role(&client_id, r)? {
                println!("{client_id} is now {role}. It takes effect the next time it connects.");
            } else {
                bail!("There is no client called {client_id}.");
            }
        }
    }
    Ok(())
}

/// The driver and address for a configured device, or why it cannot be used.
fn device_driver(
    d: &DeviceEntry,
    data_dir: &std::path::Path,
) -> Result<(Box<dyn sb_driver_api::Driver>, std::net::SocketAddr), String> {
    let port = |default: u16| d.port.unwrap_or(default);
    let resolve = |host: &str, port: u16| {
        (host, port)
            .to_socket_addrs()
            .ok()
            .and_then(|mut a| a.next())
            .ok_or_else(|| format!("could not find the address {host}."))
    };
    let host = || d.host.as_deref().ok_or_else(|| "it has no host.".to_string());
    match d.driver.as_str() {
        "x32" => Ok((Box::new(X32Driver::default()), resolve(host()?, port(10023))?)),
        "sq" => Ok((
            Box::new(sb_driver_allenheath::SqDriver::default()),
            resolve(host()?, port(sb_driver_allenheath::DEFAULT_PORT))?,
        )),
        "soundcraft" => Ok((
            Box::new(sb_driver_soundcraft::SoundcraftDriver::default()),
            resolve(host()?, port(sb_driver_soundcraft::DEFAULT_PORT))?,
        )),
        "dlive" => Ok((
            Box::new(sb_driver_dlive::DliveDriver::default()),
            resolve(host()?, port(sb_driver_dlive::DEFAULT_PORT))?,
        )),
        "wing" => Ok((
            Box::new(sb_driver_wing::WingDriver::default()),
            resolve(host()?, port(sb_driver_wing::DEFAULT_PORT))?,
        )),
        "xair" => {
            let model = match d.model.as_deref() {
                None => sb_driver_x32::XAirModel::Xr18,
                Some(w) => sb_driver_x32::XAirModel::from_config(w)
                    .ok_or_else(|| format!("the model {w} is not known; use xr12, xr16 or xr18."))?,
            };
            Ok((
                Box::new(X32Driver::xair(sb_driver_x32::X32Options::default(), model)),
                resolve(host()?, port(10024))?,
            ))
        }
        "osc" | "udp" | "tcp" | "http" | "mqtt" | "websocket" => {
            let transport = sb_driver_generic::Transport::from_driver(&d.driver).expect("listed above");
            let opts: sb_driver_generic::Options =
                serde_json::from_value(d.options.clone().unwrap_or_else(|| serde_json::json!({})))
                    .map_err(|e| format!("its options are not valid: {e}"))?;
            let controls: Vec<sb_driver_generic::ControlSpec> =
                serde_json::from_value(d.controls.clone().unwrap_or_else(|| serde_json::json!([])))
                    .map_err(|e| format!("its controls are not valid: {e}"))?;
            // A password or token, if the device has one, comes from a file as for Home Assistant.
            let secret = match d.token_file.as_deref() {
                Some(file) => {
                    let path = data_dir.join(file);
                    Some(
                        std::fs::read_to_string(&path)
                            .map_err(|e| format!("could not read the token file {}: {e}", path.display()))?
                            .trim()
                            .to_string(),
                    )
                }
                None => None,
            };
            let port = d
                .port
                .or(transport.default_port())
                .ok_or_else(|| format!("a {} device needs a port.", transport.name()))?;
            let name = host()?;
            let driver = sb_driver_generic::GenericDriver::new(transport, opts, &controls, secret, name)?;
            Ok((Box::new(driver), resolve(name, port)?))
        }
        "aes70" => {
            let opts: sb_driver_aes70::Aes70Options =
                serde_json::from_value(d.options.clone().unwrap_or_else(|| serde_json::json!({})))
                    .map_err(|e| format!("its options are not valid: {e}"))?;
            Ok((
                Box::new(sb_driver_aes70::Aes70Driver::new(opts)),
                resolve(host()?, port(sb_driver_aes70::DEFAULT_PORT))?,
            ))
        }
        "home_assistant" => {
            let file = d
                .token_file
                .as_deref()
                .ok_or("it needs token_file, a file holding a long-lived access token.")?;
            let path = data_dir.join(file);
            let token = std::fs::read_to_string(&path)
                .map_err(|e| format!("could not read the token file {}: {e}", path.display()))?
                .trim()
                .to_string();
            if token.is_empty() {
                return Err(format!("the token file {} is empty.", path.display()));
            }
            let mut opts = sb_driver_ha::HaOptions::new(token);
            if d.tls == Some(true) {
                opts.tls = Some(sb_driver_ha::tls::Tls {
                    host: host()?.to_string(),
                    cert_file: d.cert_file.as_ref().map(|f| data_dir.join(f)),
                });
            } else if d.cert_file.is_some() {
                return Err("it has a cert_file but tls is not on.".into());
            }
            Ok((
                Box::new(sb_driver_ha::HaDriver::new(opts)),
                resolve(host()?, port(sb_driver_ha::DEFAULT_PORT))?,
            ))
        }
        "artnet" | "sacn" => {
            let protocol = if d.driver == "artnet" {
                sb_driver_dmx::Protocol::Artnet
            } else {
                sb_driver_dmx::Protocol::Sacn
            };
            let fixtures: Vec<sb_driver_dmx::Fixture> = match &d.fixtures {
                Some(f) => serde_json::from_value(f.clone()).map_err(|e| format!("its fixtures are not valid: {e}"))?,
                None => Vec::new(),
            };
            let multicast = d.multicast.unwrap_or(false) && protocol == sb_driver_dmx::Protocol::Sacn;
            let address = match (d.host.as_deref(), protocol) {
                (Some(h), sb_driver_dmx::Protocol::Artnet) => resolve(h, port(sb_driver_dmx::packet::ARTNET_PORT))?,
                (Some(h), sb_driver_dmx::Protocol::Sacn) => resolve(h, port(sb_driver_dmx::packet::SACN_PORT))?,
                (None, sb_driver_dmx::Protocol::Sacn) if multicast => {
                    std::net::SocketAddr::from(([239, 255, 0, 1], sb_driver_dmx::packet::SACN_PORT))
                }
                (None, _) => return Err("it has no host.".into()),
            };
            let opts = sb_driver_dmx::DmxOptions {
                protocol,
                fixtures,
                multicast,
                source_name: format!("Switchboard {}", d.name),
            };
            sb_driver_dmx::build(&opts)?;
            Ok((Box::new(sb_driver_dmx::DmxDriver::new(opts)), address))
        }
        "companion" => {
            let list = |v: &Option<serde_json::Value>| v.clone().unwrap_or_else(|| serde_json::json!([]));
            let opts: sb_driver_companion::CompanionOptions = serde_json::from_value(serde_json::json!({
                "buttons": list(&d.buttons),
                "variables": list(&d.variables),
                "poll_ms": d.poll_ms.unwrap_or(1000),
            }))
            .map_err(|e| format!("its buttons or variables are not valid: {e}"))?;
            sb_driver_companion::build(&opts)?;
            let host = d.host.as_deref().unwrap_or("127.0.0.1");
            Ok((
                Box::new(sb_driver_companion::CompanionDriver::new(opts)),
                resolve(host, port(sb_driver_companion::DEFAULT_PORT))?,
            ))
        }
        "companion_buttons" => {
            use sb_driver_companion::satellite::{self, SatelliteDriver, SatelliteOptions};
            let default = SatelliteOptions::default();
            let opts = SatelliteOptions {
                pages: d.pages.clone().unwrap_or(default.pages),
                rows: d.rows.unwrap_or(default.rows),
                columns: d.columns.unwrap_or(default.columns),
                buttons: match &d.buttons {
                    Some(b) => {
                        serde_json::from_value(b.clone()).map_err(|e| format!("its buttons are not valid: {e}"))?
                    }
                    None => default.buttons,
                },
            };
            satellite::check(&opts)?;
            let host = d.host.as_deref().unwrap_or("127.0.0.1");
            Ok((
                Box::new(SatelliteDriver::new(opts)),
                resolve(host, port(satellite::DEFAULT_PORT))?,
            ))
        }
        other => Err(format!("the {other} driver is not available.")),
    }
}

/// Starts every surface in the config on the system's MIDI ports.
fn start_surfaces(server: &Arc<Server>, config: &sb_config::Config) {
    let Ok(json) = serde_json::to_value(config) else { return };
    let paths: Vec<String> = json
        .get("dashboards")
        .and_then(|d| d.as_array())
        .into_iter()
        .flatten()
        .filter_map(|p| p.as_str().map(String::from))
        .collect();
    for e in server.load_dashboards(&paths) {
        println!("{e}");
    }
    let (surfaces, errors) = sb_server::surfaces::from_config(&json);
    for e in errors {
        println!("{e}");
    }
    if surfaces.is_empty() {
        return;
    }
    for s in surfaces {
        match s.profile {
            sb_surface::ProfileConfig::StreamDeck { .. } => start_deck(server, s),
            sb_surface::ProfileConfig::Hardware { .. } => {
                // The port field is the address to listen on. Local only unless it is set.
                let addr = s
                    .port
                    .clone()
                    .unwrap_or_else(|| sb_server::hardware::DEFAULT_ADDR.into());
                println!("Waiting for hardware surface {} on {addr}.", s.name);
                tokio::spawn(sb_server::hardware::listen(server.clone(), s, addr));
            }
            _ => start_midi(server, s),
        }
    }
}

#[cfg(feature = "midi")]
fn start_midi(server: &Arc<Server>, s: sb_surface::SurfaceConfig) {
    println!("Looking for surface {} on MIDI.", s.name);
    let backend = Arc::new(sb_server::midi_port::Midir);
    tokio::spawn(sb_server::surfaces::keep_running(server.clone(), s, backend));
}

#[cfg(not(feature = "midi"))]
fn start_midi(_: &Arc<Server>, s: sb_surface::SurfaceConfig) {
    println!(
        "Surface {} needs MIDI, which this server was built without. Build it with --features midi.",
        s.name
    );
}

#[cfg(feature = "streamdeck")]
fn list_decks() -> anyhow::Result<()> {
    let decks = sb_server::deck_port::UsbDecks::list().map_err(anyhow::Error::msg)?;
    if decks.is_empty() {
        println!("No Stream Decks were found.");
    }
    for (model, serial) in decks {
        println!("{model}, serial number {serial}");
    }
    Ok(())
}

#[cfg(not(feature = "streamdeck"))]
fn list_decks() -> anyhow::Result<()> {
    bail!("This server was built without Stream Deck support. Build it with --features streamdeck.")
}

#[cfg(feature = "streamdeck")]
fn start_deck(server: &Arc<Server>, s: sb_surface::SurfaceConfig) {
    println!("Looking for surface {}, a Stream Deck.", s.name);
    let backend = Arc::new(sb_server::deck_port::UsbDecks);
    tokio::spawn(sb_server::surfaces::keep_running_deck(server.clone(), s, backend));
}

#[cfg(not(feature = "streamdeck"))]
fn start_deck(_: &Arc<Server>, s: sb_surface::SurfaceConfig) {
    println!(
        "Surface {} is a Stream Deck, which this server was built without. Build it with --features streamdeck.",
        s.name
    );
}

#[cfg(feature = "midi")]
async fn midi_monitor(port: &str, seconds: u64, probe: bool) -> anyhow::Result<()> {
    use sb_server::surfaces::MidiBackend;
    use sb_surface::{Feedback, Out, Profile, ProfileConfig};
    let mut link = sb_server::midi_port::Midir.open(port).map_err(|e| anyhow::anyhow!(e))?;
    let mut profile = Profile::new(ProfileConfig::MackieControl {
        strips: 8,
        touch: true,
        master: true,
    });
    if probe {
        for (control, out) in [
            ("fader1", Out::Position(0.5)),
            ("mute1", Out::Led(true)),
            ("fader1", Out::Text("Hello".into())),
        ] {
            let f = Feedback {
                control: control.into(),
                out,
            };
            let bytes: Vec<u8> = profile.encode(&f).iter().flat_map(|m| m.encode()).collect();
            println!("sent {}", hex(&bytes));
            let _ = link.to_surface.send(bytes);
        }
    }
    println!("Listening for {seconds} seconds.");
    let mut parser = sb_surface::midi::Parser::new();
    let until = tokio::time::Instant::now() + std::time::Duration::from_secs(seconds);
    while let Ok(Some(bytes)) = tokio::time::timeout_at(until, link.from_surface.recv()).await {
        let msgs = parser.feed(&bytes);
        let meaning: Vec<String> = profile
            .decode(&bytes)
            .iter()
            .map(|e| format!("{} {:?}", e.control, e.input))
            .collect();
        println!("{} | {:?} | {}", hex(&bytes), msgs, meaning.join(", "));
    }
    Ok(())
}

#[cfg(feature = "midi")]
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ")
}

#[cfg(not(feature = "midi"))]
async fn midi_monitor(_port: &str, _seconds: u64, _probe: bool) -> anyhow::Result<()> {
    bail!("This server was built without MIDI. Build it with --features midi.")
}

fn list_midi_ports() {
    #[cfg(feature = "midi")]
    {
        use sb_server::surfaces::MidiBackend;
        let ports = sb_server::midi_port::Midir.ports();
        if ports.is_empty() {
            println!("No MIDI ports found.");
        }
        for p in ports {
            println!("{p}");
        }
    }
    #[cfg(not(feature = "midi"))]
    println!("This server was built without MIDI. Build it with --features midi.");
}

/// Spaces the digits so screen readers read them one at a time.
fn spaced(code: &str) -> String {
    code.chars().map(String::from).collect::<Vec<_>>().join(" ")
}

/// The code as separate digits, twice, so there is time to type it.
fn spoken_code(device: &str, code: &str) -> String {
    let digits = code.chars().map(String::from).collect::<Vec<_>>().join(", ");
    format!("Pairing code for {device}: {digits}. Again: {digits}.")
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with_ansi(false)
        .without_time()
        .init();
    let args = Args::parse();
    if let Some(Command::MidiPorts) = args.command {
        list_midi_ports();
        return Ok(());
    }
    if let Some(Command::MidiMonitor { port, seconds, probe }) = &args.command {
        return midi_monitor(port, *seconds, *probe).await;
    }
    if let Some(Command::Decks) = args.command {
        return list_decks();
    }
    let mut store = ClientStore::open(&args.data_dir.join("clients.json"))
        .with_context(|| format!("Could not open {}", args.data_dir.display()))?;
    if let Some(Command::Clients { action }) = args.command {
        return clients_command(&mut store, action);
    }

    let config_path = args.data_dir.join("config.json");
    let mut config = if config_path.exists() {
        sb_config::load(&config_path)?
    } else {
        Config::default()
    };
    if let Some(host) = &args.x32 {
        config.devices.retain(|d| d.id != "x32-main");
        let (h, port) = match host.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') => (h.to_string(), Some(p.parse().context("The port must be a number.")?)),
            _ => (host.clone(), None),
        };
        config.devices.push(DeviceEntry {
            id: "x32-main".into(),
            driver: "x32".into(),
            name: "X32".into(),
            host: Some(h),
            port,
            max_messages_per_second: None,
            token_file: None,
            tls: None,
            cert_file: None,
            fixtures: None,
            multicast: None,
            buttons: None,
            variables: None,
            poll_ms: None,
            pages: None,
            rows: None,
            columns: None,
            model: None,
            options: None,
            controls: None,
        });
        sb_config::save(&config_path, &config)?;
        println!("Saved the X32 at {host} to {}.", config_path.display());
    }

    let host_name = hostname::get()
        .ok()
        .and_then(|h| h.into_string().ok())
        .unwrap_or_else(|| "switchboard".into());
    let name = args.name.clone().unwrap_or_else(|| host_name.clone());
    let mut engine = Engine::new();
    let mut _mock = None;
    if args.mock {
        let m = MockX32::start(MockX32Options {
            demo_names: true,
            ..Default::default()
        })
        .await?;
        let cfg = DeviceConfig {
            device_id: "x32-mock".into(),
            address: m.addr(),
            max_messages_per_second: None,
        };
        engine
            .add_device("Mock X32", Box::new(X32Driver::default()), cfg)
            .await?;
        println!("Started a mock X32 as device x32-mock.");
        _mock = Some(m);
    }
    for d in &config.devices {
        match device_driver(d, &args.data_dir) {
            Ok((driver, address)) => {
                let cfg = DeviceConfig {
                    device_id: d.id.clone(),
                    address,
                    max_messages_per_second: d.max_messages_per_second,
                };
                match engine.add_device(d.name.clone(), driver, cfg).await {
                    Ok(()) => println!("Connected to {} at {address}.", d.name),
                    Err(e) => println!("Could not connect to {}: {e}", d.name),
                }
            }
            Err(e) => println!("Skipping {}: {e}", d.name),
        }
    }
    for d in engine.devices() {
        if let Some(drv) = engine.driver(&d.id) {
            let _ = drv.refresh(RefreshScope::All).await;
        }
    }
    if engine.devices().is_empty() {
        println!("No devices are connected. Start with --x32 ADDRESS, or --mock to try a fake console.");
    }

    // The server does not exist until after this, so the code is spoken once it does.
    let (codes, mut to_speak) = tokio::sync::mpsc::unbounded_channel();
    let server = Server::new(
        engine,
        store,
        name.clone(),
        Arc::new(move |device: &str, code: &str| {
            println!("Pairing code for {device}: {}", spaced(code));
            let _ = codes.send(spoken_code(device, code));
        }),
    );
    let speaker = server.clone();
    tokio::spawn(async move {
        while let Some(text) = to_speak.recv().await {
            let mut a = Announcement::new(text, Priority::High, Category::Action);
            a.target = Target::ServerAudio;
            speaker.engine.announce(a);
        }
    });
    *server.config.lock().unwrap() = serde_json::to_value(&config)?;
    server.set_files(sb_server::Files::beside(config_path.clone()));
    if let Some(code) = &args.test_pairing_code {
        if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
            bail!("The test pairing code must be 6 digits.");
        }
        println!("Warning: using a fixed pairing code for testing. Do not use this on a shared network.");
        server.set_fixed_pairing_code(Some(code.clone()));
    }
    if let Some(line) = &args.speak_command {
        let speaker = sb_server::speak::Speaker::parse(line).map_err(anyhow::Error::msg)?;
        tokio::spawn(sb_server::speak::run(speaker, server.engine.subscribe()));
        println!("Speaking aloud with: {line}");
    }
    start_surfaces(&server, &config);
    let listener = sb_sync::transport::listen(&args.listen).await?;
    let port = listener.local_addr()?.port();
    println!("{name} is listening on port {port}.");
    println!(
        "In a web browser, open http://{}:{port}",
        browser_host(&listener, &host_name)
    );

    let _mdns = if args.no_mdns {
        None
    } else {
        advertise(&name, &host_name, port, server.clients.lock().unwrap().server_id())
    };
    tokio::select! {
        _ = server.serve(listener) => {}
        _ = tokio::signal::ctrl_c() => println!("Stopped."),
    }
    Ok(())
}

/// The name or address a browser on this network can use to reach the server.
fn browser_host(listener: &tokio::net::TcpListener, host_name: &str) -> String {
    match listener.local_addr() {
        Ok(a) if a.ip().is_loopback() => "localhost".into(),
        Ok(a) if !a.ip().is_unspecified() => match a.ip() {
            std::net::IpAddr::V6(ip) => format!("[{ip}]"),
            ip => ip.to_string(),
        },
        _ => format!("{}.local", host_name.trim_end_matches(".local")),
    }
}

fn advertise(name: &str, host: &str, port: u16, server_id: &str) -> Option<mdns_sd::ServiceDaemon> {
    let daemon = match mdns_sd::ServiceDaemon::new() {
        Ok(d) => d,
        Err(e) => {
            println!("Not advertising on the network: {e}");
            return None;
        }
    };
    let props = [("protocol", PROTOCOL_VERSION), ("server_id", server_id)];
    let info = mdns_sd::ServiceInfo::new(MDNS_SERVICE, name, &format!("{host}.local."), "", port, &props[..])
        .map(|i| i.enable_addr_auto());
    match info.and_then(|i| daemon.register(i)) {
        Ok(()) => {
            println!("Advertising on the network as {name}.");
            Some(daemon)
        }
        Err(e) => {
            println!("Not advertising on the network: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_codes_are_spoken_digit_by_digit() {
        assert_eq!(
            spoken_code("iPad", "012345"),
            "Pairing code for iPad: 0, 1, 2, 3, 4, 5. Again: 0, 1, 2, 3, 4, 5."
        );
    }
}
