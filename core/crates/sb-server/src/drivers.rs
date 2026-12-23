// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Turns a device entry of the config into a driver. Shared by the server program and by the
//! app's direct mode, so every driver works the same in both.
//!
//! Files named in an entry (token files, profiles) are read through a function the caller
//! gives, so the app can supply them from memory instead of from a folder.

use std::net::ToSocketAddrs;

use sb_config::DeviceEntry;
use sb_driver_x32::X32Driver;

/// The driver and address for a configured device, or why it cannot be used.
pub fn device_driver(
    d: &DeviceEntry,
    data_dir: &std::path::Path,
    read: &dyn Fn(&str) -> std::io::Result<String>,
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
            let profile = match d.profile.as_deref() {
                Some(file) => {
                    let p = if let Some(name) = file.strip_prefix("builtin:") {
                        sb_driver_generic::profile::Profile::builtin(name)
                            .ok_or_else(|| format!("there is no built-in profile called {name}."))??
                    } else {
                        let text = read(file).map_err(|e| format!("could not read the profile {file}: {e}"))?;
                        sb_driver_generic::profile::Profile::parse(&text).map_err(|e| format!("{file}: {e}"))?
                    };
                    if p.driver != d.driver {
                        return Err(format!(
                            "the profile {file} is for the {} driver, not {}.",
                            p.driver, d.driver
                        ));
                    }
                    Some(p)
                }
                None => None,
            };
            let (mut opts, controls) = match &profile {
                Some(p) => sb_driver_generic::profile::merge(p, d.options.as_ref(), d.controls.as_ref())?,
                None => (
                    serde_json::from_value(d.options.clone().unwrap_or_else(|| serde_json::json!({})))
                        .map_err(|e| format!("its options are not valid: {e}"))?,
                    serde_json::from_value(d.controls.clone().unwrap_or_else(|| serde_json::json!([])))
                        .map_err(|e| format!("its controls are not valid: {e}"))?,
                ),
            };
            // A certificate file is named relative to the data folder.
            if let Some(f) = &opts.cert_file {
                opts.cert_file = Some(data_dir.join(f).to_string_lossy().into_owned());
            }
            // A password or token, if the device has one, comes from a file as for Home Assistant.
            let secret = match d.token_file.as_deref() {
                Some(file) => Some(
                    read(file)
                        .map_err(|e| format!("could not read the token file {file}: {e}"))?
                        .trim()
                        .to_string(),
                ),
                None => None,
            };
            let port = d
                .port
                .or(profile.as_ref().and_then(|p| p.port))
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
            let token = read(file)
                .map_err(|e| format!("could not read the token file {file}: {e}"))?
                .trim()
                .to_string();
            if token.is_empty() {
                return Err(format!("the token file {file} is empty."));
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
