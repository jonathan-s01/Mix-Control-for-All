// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! "I am alive" tracking (modular concept 4.6): a block that goes quiet is reported by its
//! physical position, for example "between block 2 and block 4 in column 1".

use std::collections::HashMap;

use crate::descriptor::Descriptor;

/// A block that stopped reporting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    /// Block serial.
    pub serial: String,
    /// What to say, for example "Column 1, block 3 stopped responding, between block 2 and block 4".
    pub spoken: String,
}

/// Tracks the last time each block was heard.
#[derive(Debug)]
pub struct Liveness {
    blocks: Vec<(String, usize, usize, usize)>,
    last: HashMap<String, u64>,
    reported: HashMap<String, bool>,
    timeout_ms: u64,
}

impl Liveness {
    /// Start tracking all blocks of a descriptor, as heard at `now_ms`.
    pub fn new(d: &Descriptor, timeout_ms: u64, now_ms: u64) -> Self {
        let mut blocks = Vec::new();
        let mut last = HashMap::new();
        for (c, col) in d.columns.iter().enumerate() {
            for (b, block) in col.iter().enumerate() {
                blocks.push((block.serial.clone(), c, b, col.len()));
                last.insert(block.serial.clone(), now_ms);
            }
        }
        Self {
            blocks,
            last,
            reported: HashMap::new(),
            timeout_ms,
        }
    }

    /// A block spoke. Anything from a block counts, not only an alive message.
    pub fn heard(&mut self, serial: &str, now_ms: u64) {
        if let Some(t) = self.last.get_mut(serial) {
            *t = now_ms;
            self.reported.remove(serial);
        }
    }

    /// Blocks newly silent. Each fault is returned once until the block is heard again.
    pub fn check(&mut self, now_ms: u64) -> Vec<Fault> {
        let mut out = Vec::new();
        for (serial, c, b, len) in &self.blocks {
            let silent = now_ms.saturating_sub(self.last[serial]) > self.timeout_ms;
            if silent && !self.reported.get(serial).copied().unwrap_or(false) {
                self.reported.insert(serial.clone(), true);
                let between = match (*b > 0, b + 1 < *len) {
                    (true, true) => format!(", between block {} and block {}", b, b + 2),
                    (true, false) => format!(", after block {b}"),
                    (false, true) => format!(", before block {}", b + 2),
                    (false, false) => String::new(),
                };
                out.push(Fault {
                    serial: serial.clone(),
                    spoken: format!("Column {}, block {} stopped responding{between}", c + 1, b + 1),
                });
            }
        }
        out
    }
}
