// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import assert from "node:assert/strict";
import { test } from "node:test";

import { curvePath, DYN_BOX, EQ_BOX, freqPosition, gainY, graphPlace } from "../js/graphs.js";

test("frequency sits on a log scale from 20 Hz to 20 kHz", () => {
  assert.equal(freqPosition(20), 0);
  assert.ok(Math.abs(freqPosition(20000) - 1) < 1e-9);
  assert.ok(Math.abs(freqPosition(632.455532) - 0.5) < 1e-6);
});

test("gain is drawn up for boost, flat in the middle, and clamped to the plot", () => {
  const mid = EQ_BOX.y + EQ_BOX.h / 2;
  assert.equal(gainY(0), mid);
  assert.ok(gainY(6) < mid);
  assert.ok(gainY(-6) > mid);
  assert.equal(gainY(99), gainY(EQ_BOX.range));
  assert.equal(gainY(-99), gainY(-EQ_BOX.range));
});

test("the response curve starts at the left edge and ends at the right", () => {
  const d = curvePath([0, 0, 0]);
  assert.ok(d.startsWith(`M${EQ_BOX.x.toFixed(1)} `));
  assert.ok(d.includes(`L${(EQ_BOX.x + EQ_BOX.w).toFixed(1)} `));
  assert.equal(d.split("L").length, 3);
});

test("the compressor plot has a floor below zero", () => {
  assert.ok(DYN_BOX.floor < 0);
});

test("only a strip's EQ, compressor and gate are drawn as graphs", () => {
  assert.equal(graphPlace("x32:ch/01/mix/fader"), null);
  assert.deepEqual(graphPlace("x32:ch/01/eq"), { device: "x32", strip: "ch/01", section: "eq" });
  assert.deepEqual(graphPlace("x32:ch/01/gate/thr"), { device: "x32", strip: "ch/01", section: "gate" });
  assert.equal(graphPlace("x32:ch/01/eqx"), null);
});
