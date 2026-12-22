// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import assert from "node:assert/strict";
import { test } from "node:test";

import { describeSelector, describeStyle } from "../js/editor.js";

test("a selector is read out in plain words", () => {
  assert.equal(describeSelector("all"), "Every item inside");
  assert.equal(describeSelector({ kind: "fader" }), "Items of kind fader");
  assert.equal(describeSelector({ row: 2 }), "Row 2");
  assert.equal(describeSelector({ alternating_rows: { odd: true } }), "Every other row, starting with the second of each pair");
  assert.equal(describeSelector({ checkerboard: { odd: false } }), "Chessboard pattern, first of each pair");
});

test("a rule's style is read out, and an empty one says so", () => {
  assert.equal(describeStyle({ background: "accent", text: { size: 20 } }), "background accent, text size 20");
  assert.equal(describeStyle({}), "no changes");
});
