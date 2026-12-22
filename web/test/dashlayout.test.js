// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import assert from "node:assert/strict";
import { test } from "node:test";

import { bankText, coerce, itemNumber, itemPath, meterIdOf, sizeOf, sourceKey, sourceOf, splitTarget, themeVars } from "../js/dashlayout.js";

test("sizes are in rem and fill grows", () => {
  assert.deepEqual(sizeOf("huge"), { min: 300 / 16, grow: false });
  assert.deepEqual(sizeOf(32), { min: 2, grow: false });
  assert.deepEqual(sizeOf("fill"), { min: 0, grow: true });
  assert.deepEqual(sizeOf(undefined), { min: 0, grow: false });
});

test("a theme becomes the page's colours and leaves out what it lacks", () => {
  const v = themeVars({ colors: { surface: "#000000", text: "#FFFFFF", accent: "#00FFFF" } });
  assert.equal(v["--back"], "#000000");
  assert.equal(v["--on-accent"], "#000000");
  assert.equal("--error" in v, false);
});

test("variables are typed", () => {
  assert.equal(coerce("3"), 3);
  assert.equal(coerce("true"), true);
  assert.equal(coerce("show"), "show");
  assert.equal(coerce(" "), " ");
});

test("targets and repeated nodes", () => {
  assert.deepEqual(splitTarget("x32-main:ch/01/fader"), ["x32-main", "ch/01/fader"]);
  assert.equal(splitTarget("3"), null);
  assert.equal(itemPath("strip:ch/09"), "ch/09");
  assert.equal(itemPath("strip"), null);
  assert.equal(itemNumber("strip:ch/09"), 9);
  assert.equal(meterIdOf("x32-main:ch/01/meter"), "x32-main:ch/01");
});

test("banks say which channels they show", () => {
  const kids = [9, 10, 16].map((n) => ({ id: `strip:ch/${String(n).padStart(2, "0")}` }));
  assert.equal(bankText(kids, [2, 4]), "Channels 9 to 16");
  assert.equal(bankText([kids[0]], [2, 4]), "Channel 9");
  assert.equal(bankText([], [2, 4]), "Page 2 of 4");
});

test("sources round trip through the address", () => {
  for (const s of [{ builtin: "focus", device: "x32-main" }, { file: "wall.json" }]) {
    assert.deepEqual(sourceOf(sourceKey(s)), s);
  }
  assert.equal(sourceOf("nonsense"), null);
});
