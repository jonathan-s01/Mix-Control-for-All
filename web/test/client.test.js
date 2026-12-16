// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import assert from "node:assert/strict";
import test from "node:test";

import { Client } from "../js/client.js";

const tick = () => new Promise((r) => setImmediate(r));
const fader = { path: "ch/01/fader", kind: "level", name: "Vocal level", group: "ch/01", unit: "db" };
const SNAPSHOT = {
  type: "snapshot",
  devices: [{ id: "x32", kind: "x32", name: "Console", health: "connected" }],
  trees: { x32: { groups: [{ path: "ch/01", name: "Vocal", kind: "channel", parent: "ch", roles: {} }], params: [fader] } },
  values: { "x32:ch/01/fader": -6 },
};
const ID = "x32:ch/01/fader";

/** A client on a pretend socket. `events` collects what it reports. */
function setup(t, saved = { clientId: "web-1", token: "tok" }) {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  const sockets = [];
  class Socket {
    constructor(url) {
      this.url = url;
      this.sent = [];
      sockets.push(this);
    }
    send(text) {
      this.sent.push(JSON.parse(text));
    }
    close() {}
    get last() {
      return this.sent.at(-1);
    }
    reply(m) {
      this.onmessage({ data: JSON.stringify(m) });
    }
  }
  const c = new Client({ url: "ws://x", name: "Test", saved, save: () => {}, Socket });
  const events = [];
  for (const e of ["state", "pairError", "tree", "devices", "value", "announce", "error"]) {
    c.on(e, (...a) => events.push([e, ...a]));
  }
  c.connect();
  const online = () => {
    const s = sockets.at(-1);
    s.onopen();
    s.reply({ type: "welcome", server_id: "s", protocol: "1.0", role: "admin", config_rev: 1 });
    s.reply(SNAPSHOT);
    events.length = 0;
    return s;
  };
  return { c, sockets, events, online, saved };
}

const delta = (value, txn) => ({
  type: "delta",
  changes: [{ param: ID, value, source: "client", ts: 0, ...(txn ? { txn } : {}) }],
});

test("pairs, keeps the token and subscribes", (t) => {
  const { c, sockets, events, saved } = setup(t, { clientId: "web-1", token: null });
  const s = sockets[0];
  s.onopen();
  assert.equal(s.last.type, "hello");
  assert.ok(!("token" in s.last));
  s.reply({ type: "pairing_required", text: "Enter the code." });
  assert.equal(c.state, "pairing");
  c.pair("123456");
  assert.deepEqual(s.last, { type: "pair", code: "123456" });
  s.reply({ type: "error", code: "bad_code", message: "That code is not right." });
  assert.deepEqual(events.at(-1), ["pairError", "That code is not right."]);
  s.reply({ type: "paired", token: "new", role: "admin" });
  assert.equal(saved.token, "new");
  s.reply({ type: "welcome", server_id: "s", protocol: "1.0", role: "admin", config_rev: 1 });
  assert.deepEqual(s.last, { type: "subscribe", scopes: ["*"] });
  s.reply(SNAPSHOT);
  assert.equal(c.state, "online");
  assert.equal(c.values.get(ID), -6);
});

test("a refused token asks for pairing again", (t) => {
  const { sockets, saved } = setup(t);
  sockets[0].onopen();
  assert.equal(sockets[0].last.token, "tok");
  sockets[0].reply({ type: "pairing_required", text: "Enter the code." });
  assert.equal(saved.token, null);
});

test("a change shows at once and only the newest of later ones is sent", async (t) => {
  const { c, online } = setup(t);
  const s = online();
  const sets = () => s.sent.filter((m) => m.type === "set").map((m) => m.value);
  const done = c.set(ID, -5);
  c.set(ID, -4);
  c.set(ID, -3);
  assert.equal(c.values.get(ID), -3);
  assert.deepEqual(sets(), [-5]);
  s.reply(delta(-5, s.last.txn));
  await tick();
  assert.equal(c.values.get(ID), -3, "an old reply does not pull it back");
  assert.deepEqual(sets(), [-5, -3]);
  s.reply(delta(-3.02, s.last.txn));
  assert.equal(await done, true);
  assert.equal(c.values.get(ID), -3.02, "the device's own rounding");
});

test("a refused change goes back and says why", async (t) => {
  const { c, online } = setup(t);
  const s = online();
  const done = c.set(ID, 3);
  s.reply({ type: "error", code: "locked", message: "Locked.", txn: s.last.txn });
  await assert.rejects(done, /Locked/);
  assert.equal(c.values.get(ID), -6);
});

test("a dangerous change waits for an answer", async (t) => {
  for (const yes of [true, false]) {
    const { c, online } = setup(t);
    const s = online();
    let asked;
    const done = c.set(ID, 0, async (text) => {
      asked = text;
      assert.equal(c.values.get(ID), -6, "not shown as changed while asking");
      return yes;
    });
    s.reply({ type: "confirm_required", action: "set", confirm_token: "ct", text: "Really?", txn: s.last.txn });
    await tick();
    assert.equal(asked, "Really?");
    if (yes) {
      assert.equal(s.last.confirm_token, "ct");
      s.reply(delta(0, s.last.txn));
    }
    assert.equal(await done, yes);
    assert.equal(c.values.get(ID), yes ? 0 : -6);
    t.mock.timers.reset();
  }
});

test("no reply is reported", async (t) => {
  const { c, online } = setup(t);
  online();
  const done = c.set(ID, 0);
  t.mock.timers.tick(3000);
  await assert.rejects(done, /did not reply/);
  assert.equal(c.values.get(ID), -6);
});

test("a trigger's done message answers it and other announcements are passed on", async (t) => {
  const { c, online, events } = setup(t);
  const s = online();
  const done = c.trigger("x32:scene/1");
  const say = (key) => ({ text: "x", priority: "normal", category: "action", interrupt: false, coalesce_key: key });
  s.reply({ type: "announce", announcement: say("other") });
  s.reply({ type: "announce", announcement: say(s.last.txn) });
  assert.equal(await done, true);
  assert.equal(events.filter(([e]) => e === "announce").length, 1);
});

test("reconnects with growing waits and asks for everything again", async (t) => {
  const { c, sockets, online } = setup(t);
  const s = online();
  const pending = c.set(ID, 0);
  s.onclose();
  await assert.rejects(pending, /lost/);
  assert.equal(c.state, "offline");
  await assert.rejects(c.set(ID, 0), /Not connected/);
  assert.equal(c.values.get(ID), -6, "nothing unsent stays on show");
  t.mock.timers.tick(1000);
  assert.equal(sockets.length, 2);
  sockets[1].onclose();
  t.mock.timers.tick(1000);
  assert.equal(sockets.length, 2);
  t.mock.timers.tick(1000);
  assert.equal(sockets.length, 3);
  online();
  assert.equal(c.state, "online");
  s.onclose();
  assert.equal(c.state, "online", "an old socket changes nothing");
});

test("a server with another protocol is not tried again", (t) => {
  const { c, sockets, events } = setup(t);
  sockets[0].onopen();
  sockets[0].reply({ type: "error", code: "protocol_mismatch", message: "Update the app." });
  sockets[0].onclose();
  assert.deepEqual(events.at(-1), ["state", "offline", "Update the app."]);
  t.mock.timers.tick(60000);
  assert.equal(sockets.length, 1);
  assert.equal(c.state, "offline");
});

test("one device's snapshot leaves the others alone", (t) => {
  const { c, online, events } = setup(t);
  const s = online();
  s.reply({
    type: "snapshot",
    devices: [{ id: "lights", kind: "artnet", name: "Lights", health: "connected" }],
    trees: { lights: { groups: [], params: [] } },
    values: {},
  });
  assert.equal(c.devices.length, 2);
  assert.equal(c.values.get(ID), -6);
  assert.deepEqual(events, [["tree", "lights"]]);
  s.reply({ ...SNAPSHOT, trees: { x32: { groups: [], params: [] } }, values: {} });
  assert.equal(c.devices.length, 2);
  assert.equal(c.values.has(ID), false, "a parameter that is gone has no value");
});

test("speaks the peak of the last second, then stops the meters", async (t) => {
  const { c, online } = setup(t);
  const s = online();
  const peak = c.meterPeak("x32:ch/01");
  assert.deepEqual(s.last, { type: "meter_watch", params: ["x32:ch/01"] });
  const frame = (db) => s.reply({ type: "meters", frames: [{ param: "x32:ch/01", db }] });
  frame(-3);
  t.mock.timers.tick(600);
  frame(-20);
  frame(null);
  t.mock.timers.tick(650);
  assert.equal(await peak, -20);
  t.mock.timers.tick(10000);
  assert.deepEqual(s.last, { type: "meter_watch", params: [] });
  const none = c.meterPeak("x32:ch/01");
  t.mock.timers.tick(1250);
  await assert.rejects(none, /No meter readings/);
});
