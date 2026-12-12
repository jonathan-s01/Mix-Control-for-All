// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

//! Undo and redo (spec 9.2): unlimited within a session; the last 200 operations persist.

use serde::{Deserialize, Serialize};

use crate::model::Panel;
use crate::ops::{Op, apply_all};

/// Operations kept when saving history.
pub const HISTORY_KEPT: usize = 200;

/// One batch: what was done and what undoes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// The operations as applied.
    pub ops: Vec<Op>,
    /// The operations that undo them, in order.
    pub inverse: Vec<Op>,
}

/// Edit history.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    /// Done batches, oldest first.
    pub done: Vec<Entry>,
    /// Undone batches, most recently undone last.
    pub undone: Vec<Entry>,
}

/// What an edit, undo or redo did.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// The operations applied to the panels.
    pub ops: Vec<Op>,
    /// Spoken summary.
    pub spoken: String,
}

impl History {
    /// Applies a batch and records it. Clears redo.
    pub fn edit(&mut self, panels: &mut Vec<Panel>, ops: Vec<Op>) -> Result<Change, String> {
        if ops.is_empty() {
            return Err("There is nothing to change.".into());
        }
        let (inverse, spoken) = apply_all(panels, &ops)?;
        self.done.push(Entry {
            ops: ops.clone(),
            inverse,
        });
        self.undone.clear();
        Ok(Change {
            ops,
            spoken: spoken.join(" "),
        })
    }

    /// Undoes the last batch.
    pub fn undo(&mut self, panels: &mut Vec<Panel>) -> Result<Change, String> {
        let e = self.done.pop().ok_or("There is nothing to undo.")?;
        match apply_all(panels, &e.inverse) {
            Ok((_, spoken)) => {
                let ops = e.inverse.clone();
                self.undone.push(e);
                Ok(Change {
                    ops,
                    spoken: format!("Undone. {}", spoken.join(" ")),
                })
            }
            Err(err) => {
                self.done.push(e);
                Err(err)
            }
        }
    }

    /// Redoes the last undone batch.
    pub fn redo(&mut self, panels: &mut Vec<Panel>) -> Result<Change, String> {
        let e = self.undone.pop().ok_or("There is nothing to redo.")?;
        match apply_all(panels, &e.ops) {
            Ok((_, spoken)) => {
                let ops = e.ops.clone();
                self.done.push(e);
                Ok(Change {
                    ops,
                    spoken: format!("Redone. {}", spoken.join(" ")),
                })
            }
            Err(err) => {
                self.undone.push(e);
                Err(err)
            }
        }
    }

    /// A copy trimmed to the last 200 operations, for saving.
    pub fn trimmed(&self) -> History {
        let mut out = self.clone();
        let count = |v: &[Entry]| v.iter().map(|e| e.ops.len()).sum::<usize>();
        while count(&out.done) + count(&out.undone) > HISTORY_KEPT {
            if !out.undone.is_empty() {
                out.undone.remove(0);
            } else {
                out.done.remove(0);
            }
        }
        out
    }
}
