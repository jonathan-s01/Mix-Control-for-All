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
                if let Device::Hello { descriptor } = m {
                    pending.extend(msgs);
                    return Some(descriptor);
                }
            }
        }
    })
    .await;
    let Ok(Some(desc)) = hello else {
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
