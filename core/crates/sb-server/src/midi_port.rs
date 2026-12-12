// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! MIDI ports through midir (spec 4.4): ALSA on Linux, CoreMIDI on macOS, WinMM on Windows.
//! Each open surface gets a thread that owns its ports and notices when they disappear.

use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use midir::{MidiInput, MidiOutput};
use tokio::sync::mpsc;

use crate::surfaces::{MidiBackend, MidiLink};

const CLIENT: &str = "Switchboard";
/// How often a port thread checks that its device is still plugged in.
const PRESENCE_CHECK: Duration = Duration::from_secs(2);

/// The system's MIDI ports.
pub struct Midir;

fn find(names: Vec<String>, hint: &str) -> Option<usize> {
    let h = hint.to_lowercase();
    names.iter().position(|n| n.to_lowercase().contains(&h))
}

impl MidiBackend for Midir {
    fn ports(&self) -> Vec<String> {
        let Ok(input) = MidiInput::new(CLIENT) else {
            return vec![];
        };
        let mut v: Vec<String> = input.ports().iter().filter_map(|p| input.port_name(p).ok()).collect();
        if let Ok(output) = MidiOutput::new(CLIENT) {
            for p in output.ports() {
                if let Ok(n) = output.port_name(&p)
                    && !v.contains(&n)
                {
                    v.push(n);
                }
            }
        }
        v
    }

    fn open(&self, hint: &str) -> Result<MidiLink, String> {
        let input = MidiInput::new(CLIENT).map_err(|e| e.to_string())?;
        let output = MidiOutput::new(CLIENT).map_err(|e| e.to_string())?;
        let in_ports = input.ports();
        let out_ports = output.ports();
        let in_names: Vec<String> = in_ports
            .iter()
            .map(|p| input.port_name(p).unwrap_or_default())
            .collect();
        let out_names: Vec<String> = out_ports
            .iter()
            .map(|p| output.port_name(p).unwrap_or_default())
            .collect();
        let i = find(in_names.clone(), hint).ok_or_else(|| format!("no MIDI input matches {hint:?}"))?;
        let o = find(out_names, hint).ok_or_else(|| format!("no MIDI output matches {hint:?}"))?;
        let in_name = in_names[i].clone();
        let (from_tx, from_rx) = mpsc::unbounded_channel();
        let conn_in = input
            .connect(
                &in_ports[i],
                "switchboard-in",
                move |_, bytes, _| {
                    let _ = from_tx.send(bytes.to_vec());
                },
                (),
            )
            .map_err(|e| e.to_string())?;
        let mut conn_out = output
            .connect(&out_ports[o], "switchboard-out")
            .map_err(|e| e.to_string())?;
        let (to_tx, to_rx) = std::sync::mpsc::channel::<Vec<u8>>();
        std::thread::Builder::new()
            .name(format!("midi {in_name}"))
            .spawn(move || {
                let _keep = conn_in;
                loop {
                    match to_rx.recv_timeout(PRESENCE_CHECK) {
                        Ok(bytes) => {
                            let _ = conn_out.send(&bytes);
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            // Unplugged: end, so the surface runner looks for it again.
                            let still = MidiInput::new(CLIENT)
                                .is_ok_and(|m| m.ports().iter().any(|p| m.port_name(p).is_ok_and(|n| n == in_name)));
                            if !still {
                                return;
                            }
                        }
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(MidiLink {
            to_surface: to_tx,
            from_surface: from_rx,
        })
    }
}
