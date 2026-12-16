// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import assert from "node:assert/strict";
import test from "node:test";

import { Announcer } from "../js/announcer.js";

/** Just enough of a page to hold paragraphs. */
function region() {
  const r = {
    said: [],
    append: (p) => {
      r.said.push(p.textContent);
      r.showing = (r.showing ?? 0) + 1;
    },
    ownerDocument: { createElement: () => ({ remove: () => r.showing-- }) },
  };
  return r;
}

function setup(t, speech = null) {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const polite = region();
  const urgent = region();
  const visible = {};
  const a = new Announcer({ polite, urgent, visible, speech });
  return { a, polite, urgent, visible };
}

const server = (text, over = {}) => ({
  text,
  priority: "normal",
  category: "value",
  interrupt: false,
  coalesce_key: null,
  ...over,
});

test("urgent messages go to the region that interrupts", (t) => {
  const { a, polite, urgent, visible } = setup(t);
  a.announce(server("Vocal, minus 6 dB"));
  a.announce(server("Console lost", { priority: "critical" }));
  a.announce(server("Now", { interrupt: true }));
  t.mock.timers.tick(60);
  assert.deepEqual(polite.said, ["Vocal, minus 6 dB"]);
  assert.deepEqual(urgent.said, ["Console lost Now"]);
  assert.equal(visible.textContent, "Now");
  assert.deepEqual(a.log, ["Now", "Console lost", "Vocal, minus 6 dB"]);
});

test("only the newest of a kind is spoken", (t) => {
  const { a, polite } = setup(t);
  a.say("minus 6 dB", { key: "f" });
  a.say("muted");
  a.say("minus 5 dB", { key: "f" });
  t.mock.timers.tick(60);
  assert.deepEqual(polite.said, ["muted minus 5 dB"]);
});

test("the same words twice are spoken twice, and old text goes away", (t) => {
  const { a, polite } = setup(t);
  a.say("Last strip.");
  t.mock.timers.tick(60);
  a.say("Last strip.");
  t.mock.timers.tick(60);
  assert.equal(polite.said.length, 2);
  t.mock.timers.tick(4000);
  assert.equal(polite.showing, 0);
});

test("speaks aloud only when asked to", (t) => {
  const spoken = [];
  globalThis.SpeechSynthesisUtterance = class {
    constructor(text) {
      this.text = text;
    }
  };
  const { a } = setup(t, { speak: (u) => spoken.push(u.text), cancel: () => spoken.push("cancel") });
  a.say("one");
  t.mock.timers.tick(60);
  a.aloud = true;
  a.say("two");
  t.mock.timers.tick(60);
  a.say("three", { urgent: true });
  t.mock.timers.tick(60);
  assert.deepEqual(spoken, ["two", "cancel", "three"]);
});
