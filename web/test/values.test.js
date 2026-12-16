// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

import { EntryError, parseEntry, speakMeter, speakValue, stepValue } from "../js/values.js";

const vectors = JSON.parse(readFileSync(new URL("../../spec/vectors/values.json", import.meta.url), "utf8"));
const defs = new Map(vectors.defs.map((d) => [d.name, d]));

/** Runs every case and reports all the wrong ones together. */
function check(cases, run) {
  assert.ok(cases.length > 0);
  const wrong = [];
  for (const c of cases) {
    let got;
    try {
      got = run(c, defs.get(c.def));
    } catch (e) {
      got = `threw ${e}`;
    }
    if (got !== true) wrong.push(`${JSON.stringify(c)} gave ${JSON.stringify(got)}`);
  }
  assert.equal(wrong.length, 0, `${wrong.length} of ${cases.length} wrong:\n${wrong.slice(0, 15).join("\n")}`);
}

const close = (a, b) => (typeof a === "number" && typeof b === "number" ? Math.abs(a - b) < 1e-9 : a === b);

test("speaks values as the core does", () => {
  check(vectors.speak, (c, d) => {
    const got = [speakValue(d, c.value), speakValue(d, c.value, true)];
    return (got[0] === c.text && got[1] === c.short) || got;
  });
});

test("reads typed values as the core does", () => {
  check(vectors.parse, (c, d) => {
    try {
      const got = parseEntry(d, c.typed);
      return (!("error" in c) && close(got, c.value)) || got;
    } catch (e) {
      if (!(e instanceof EntryError)) throw e;
      return e.message === c.error || e.message;
    }
  });
});

test("steps values as the core does", () => {
  check(vectors.step, (c, d) => {
    const got = stepValue(d, c.value, c.steps, c.size);
    return (c.to.length === 0 ? got === undefined : close(got, c.to[0])) || String(got);
  });
});

test("speaks meters as the core does", () => {
  check(vectors.meter, (c) => speakMeter(c.name, c.peak) === c.text || speakMeter(c.name, c.peak));
});

test("log numbers step by octave fractions, like the core", () => {
  const def = {
    kind: "number",
    unit: "hz",
    log: true,
    range: { min: 20, max: 20000 },
    steps: { fine: 1 / 12, coarse: 1 / 3 },
  };
  assert.ok(Math.abs(stepValue(def, 1000, 12, "fine") - 2000) < 1e-6);
  assert.equal(stepValue(def, 1000, 100, "coarse"), 20000);
  assert.equal(speakValue(def, 2000), "2 kilohertz");
});
