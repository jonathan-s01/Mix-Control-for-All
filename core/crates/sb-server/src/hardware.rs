// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Devices on the custom hardware protocol over TCP (spec 11). The device connects, sends its
//! descriptor, and the server runs a surface for it exactly as for any other surface.

use std::sync::Arc;
use std::time::Duration;

use sb_hardware::{Decoder, Device, Host, Liveness, SILENT_MS, encode};
use sb_surface::{Feedback, SayKind, SurfaceConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use crate::Server;
use crate::surfaces::{DeckLink, run, say};

/// Where to listen when the config gives no address. Local only: a device on this port can
/// change the mixer, and nothing authenticates it yet (spec/verify.md).
pub const DEFAULT_ADDR: &str = "127.0.0.1:7340";

/// How long a device has to introduce itself.
const HELLO_WAIT: Duration = Duration::from_secs(10);

/// Accepts devices on `addr` for ever. `template` supplies the surface's name, device,
/// announcer and layers; its controls come from each device.
pub async fn listen(server: Arc<Server>, template: SurfaceConfig, addr: String) {
    let listener = match TcpListener::bind(&addr).await {
        Ok(l) => l,
        Err(e) => {
            tracing::warn!("Hardware surface {}: cannot listen on {addr}: {e}.", template.name);
            return;
        }
    };
    loop {
        match listener.accept().await {
            Ok((stream, peer)) => {
                tracing::info!("Hardware surface {}: connection from {peer}.", template.name);
                tokio::spawn(serve(server.clone(), template.clone(), stream));
            }
            Err(e) => {
                tracing::warn!("Hardware surface {}: accept failed: {e}.", template.name);
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

/// Serves one device until it disconnects.
pub async fn serve(server: Arc<Server>, template: SurfaceConfig, stream: TcpStream) {
    let (mut rd, mut wr) = stream.into_split();
    let mut dec = Decoder::new();
    let mut buf = [0u8; 4096];
    let mut pending: Vec<Device> = Vec::new();
    let hello = tokio::time::timeout(HELLO_WAIT, async {
        loop {
            let n = rd.read(&mut buf).await.ok().filter(|n| *n > 0)?;
            let mut msgs = dec.push::<Device>(&buf[..n]).into_iter().filter_map(Result::ok);
            while let Some(m) = msgs.next() {
                if let Device::Hello { descriptor, token } = m {
                    pending.extend(msgs);
                    return Some((descriptor, token));
                }
            }
        }
    })
    .await;
    let Ok(Some((desc, token))) = hello else {
        tracing::warn!("Hardware surface {}: no descriptor received.", template.name);
        return;
    };
    if let Err(e) = desc.validate() {
        say(
            &server,
            &template,
            format!("{} was refused: {e}.", desc.model),
            SayKind::Action,
        );
        return;
    }
    // Nothing the device sends counts until it has proved who it is.
    let id = device_id(&desc);
    let known = token.as_deref().and_then(|t| server.device_token(t, &id)).is_some();
    if !known {
        pending.clear();
        if !pair(&server, &template, &desc, &id, &mut rd, &mut wr, &mut dec, &mut buf).await {
            return;
        }
    }
    let mapping = desc.mapping();
    let wire_to_surface: std::collections::HashMap<_, _> =
        mapping.iter().map(|(w, c)| (w.clone(), c.id.clone())).collect();
    let surface_to_wire: std::collections::HashMap<_, _> =
        mapping.iter().map(|(w, c)| (c.id.clone(), w.clone())).collect();
    let owners = desc.owners();
    let mut config = template.clone();
    config.profile = desc.profile();

    let (ev_tx, ev_rx) = mpsc::unbounded_channel();
    let (fb_tx, fb_rx) = std::sync::mpsc::channel::<Feedback>();
    let (wire_tx, mut wire_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    // Feedback arrives on a plain channel (the same link type as a Stream Deck), so a thread
    // translates it to wire messages.
    std::thread::spawn(move || {
        while let Ok(mut f) = fb_rx.recv() {
            let Some(wire) = surface_to_wire.get(&f.control) else {
                continue;
            };
            f.control = wire.clone();
            if let Ok(b) = encode(&Host::from_feedback(&f))
                && wire_tx.send(b).is_err()
            {
                break;
            }
        }
    });
    let link = DeckLink {
        size: (0, 0, 0),
        to_deck: fb_tx,
        from_deck: ev_rx,
    };
    let mut surface_task = tokio::spawn(run(server.clone(), config.clone(), link));
    let mut liveness = Liveness::new(&desc, SILENT_MS, now());
    let mut tick = tokio::time::interval(Duration::from_secs(1));

    let handle = |m: Device, liveness: &mut Liveness| match m {
        Device::Alive { serial } => liveness.heard(&serial, now()),
        Device::Event { control, input } => {
            if let Some(serial) = owners.get(&control) {
                liveness.heard(serial, now());
            }
            if let Some(id) = wire_to_surface.get(&control) {
                let _ = ev_tx.send(sb_surface::InputEvent {
                    control: id.clone(),
                    input: input.into(),
                });
            }
        }
        _ => {}
    };
    for m in pending {
        handle(m, &mut liveness);
    }
    loop {
        tokio::select! {
            n = rd.read(&mut buf) => {
                let Ok(n) = n else { break };
                if n == 0 { break }
                for m in dec.push::<Device>(&buf[..n]).into_iter().filter_map(Result::ok) {
                    handle(m, &mut liveness);
                }
            }
            Some(bytes) = wire_rx.recv() => {
                if wr.write_all(&bytes).await.is_err() { break }
            }
            _ = tick.tick() => {
                for f in liveness.check(now()) {
                    say(&server, &config, f.spoken, SayKind::Action);
                }
            }
            _ = &mut surface_task => break,
        }
    }
    surface_task.abort();
    tracing::info!("Hardware surface {} disconnected.", config.name);
}

fn now() -> u64 {
    sb_sync::now_ms()
}

/// The ID a device is paired under: its first block's serial number.
fn device_id(desc: &sb_hardware::Descriptor) -> String {
    let serial = desc
        .columns
        .iter()
        .flatten()
        .map(|b| b.serial.as_str())
        .next()
        .unwrap_or("unknown");
    format!("hw-{serial}")
}

/// How many wrong codes a device may send before it is cut off.
const PAIR_ATTEMPTS: u32 = 3;
/// How long a person has to read the code and type it on the device.
const PAIR_WAIT: Duration = Duration::from_secs(120);

/// Pairs a device that has no valid token: shows a code at the server, waits for the device to
/// send it back, and gives the device a token. Returns false if the device was turned away.
#[allow(clippy::too_many_arguments)]
async fn pair(
    server: &Arc<Server>,
    template: &SurfaceConfig,
    desc: &sb_hardware::Descriptor,
    id: &str,
    rd: &mut tokio::net::tcp::OwnedReadHalf,
    wr: &mut tokio::net::tcp::OwnedWriteHalf,
    dec: &mut Decoder,
    buf: &mut [u8],
) -> bool {
    let refuse = |text: String| encode(&Host::Refused { message: text });
    let (code, fixed) = match server.device_code(&desc.model) {
        Ok(c) => c,
        Err(why) => {
            if let Ok(b) = refuse(why.into()) {
                let _ = wr.write_all(&b).await;
            }
            return false;
        }
    };
    let prompt = Host::PairRequired {
        text: "Enter the 6-digit pairing code shown on the server.".into(),
    };
    if let Ok(b) = encode(&prompt)
        && wr.write_all(&b).await.is_err()
    {
        return false;
    }
    say(
        server,
        template,
        format!("{} wants to pair. The code is on the server screen.", desc.model),
        SayKind::Action,
    );
    let started = tokio::time::Instant::now();
    let mut left = PAIR_ATTEMPTS;
    while let Some(wait) = PAIR_WAIT.checked_sub(started.elapsed()) {
        let Ok(Ok(n)) = tokio::time::timeout(wait, rd.read(buf)).await else {
            break;
        };
        if n == 0 {
            break;
        }
        for m in dec.push::<Device>(&buf[..n]).into_iter().filter_map(Result::ok) {
            let Device::Pair { code: typed } = m else { continue };
            if typed.trim() == code {
                return match server.device_paired(id, &desc.model) {
                    Ok(token) => match encode(&Host::Paired { token }) {
                        Ok(b) => wr.write_all(&b).await.is_ok(),
                        Err(_) => false,
                    },
                    Err(e) => {
                        if let Ok(b) = refuse(format!("The server could not save the pairing: {e}")) {
                            let _ = wr.write_all(&b).await;
                        }
                        false
                    }
                };
            }
            left -= 1;
            let locked = server.device_wrong_code(fixed);
            if locked || left == 0 {
                if let Ok(b) = refuse("Too many wrong codes. Connect again for a new code.".into()) {
                    let _ = wr.write_all(&b).await;
                }
                return false;
            }
        }
    }
    false
}
