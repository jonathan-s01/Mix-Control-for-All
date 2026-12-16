// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import assert from "node:assert/strict";
import test from "node:test";

import { Tree } from "../js/client.js";
import { pages, sendsOf, stripFor, stripLabel, stripValue } from "../js/pages.js";

const group = (path, name, kind, parent = null, roles = {}) => ({ path, name, kind, parent, roles });
const level = (path) => ({ path, kind: "level", name: path, group: path.slice(0, path.lastIndexOf("/")), unit: "db", has_off: true });
const toggle = (path) => ({ path, kind: "toggle", name: path, group: path.slice(0, path.lastIndexOf("/")), unit: "none" });

const tree = new Tree({
  groups: [
    group("ch", "Channels", "device"),
    group("bus", "Buses", "device"),
    group("mutegroup", "Mute groups", "device"),
    group("scene", "Scenes", "scene_list"),
    group("house", "House lights", "device"),
    group("ch/01", "Vocal", "channel", "ch", { fader: "ch/01/fader", mute: "ch/01/mute" }),
    group("ch/02", "Channel 2", "channel", "ch", { fader: "ch/02/fader" }),
    group("bus/03", "Drum wedge", "bus", "bus", { fader: "bus/03/fader" }),
    group("ch/01/send", "Sends", "device", "ch/01"),
    group("ch/01/send/03", "Send 3", "device", "ch/01/send"),
    group("mutegroup/1", "Mute group 1", "device", "mutegroup"),
  ],
  params: [
    level("ch/01/fader"),
    toggle("ch/01/mute"),
    level("ch/01/send/03/level"),
    toggle("ch/01/send/03/on"),
    level("ch/02/fader"),
    level("bus/03/fader"),
    toggle("mutegroup/1/on"),
    toggle("house/on"),
  ],
});

test("mixer pages, scenes, other groups, then a sends page for each bus", () => {
  assert.deepEqual(
    pages(tree).map((p) => [p.id, p.title]),
    [
      ["inputs", "Inputs"],
      ["buses", "Buses"],
      ["mute-groups", "Mute groups"],
      ["scenes", "Scenes"],
      ["group-house", "House lights"],
      ["sends-bus-03", "Sends to Drum wedge"],
    ],
  );
  const sends = pages(tree).at(-1).strips;
  assert.deepEqual(sends.map((s) => [s.id, s.name, s.meter]), [["ch/01/send/03", "Vocal", "ch/01"]]);
});

test("a strip's sends are named after the buses", () => {
  assert.deepEqual(sendsOf(tree, "ch/01").map(stripLabel), ["Drum wedge, bus 3"]);
  assert.deepEqual(sendsOf(tree, "ch/02"), []);
});

test("a name that is only the number is said once", () => {
  assert.equal(stripLabel(stripFor(tree, "ch/01")), "Vocal, channel 1");
  assert.equal(stripLabel(stripFor(tree, "ch/02")), "Channel 2");
  assert.equal(stripFor(tree, "ch/99"), null);
});

test("a mute group's strip is its switch", () => {
  const s = stripFor(tree, "mutegroup/1");
  assert.equal(s.mute, "mutegroup/1/on");
  assert.equal(s.fader, undefined);
});

test("a strip says its level, then what needs attention", () => {
  const value = (values) => (p) => values[p];
  const vocal = stripFor(tree, "ch/01");
  assert.equal(stripValue(tree, vocal, value({ "ch/01/fader": -6, "ch/01/mute": true })), "minus 6 dB, muted");
  assert.equal(stripValue(tree, vocal, value({ "ch/01/fader": null, "ch/01/mute": false })), "off");
  assert.equal(stripValue(tree, vocal, value({})), "value not known yet");
  const [send] = sendsOf(tree, "ch/01");
  assert.equal(
    stripValue(tree, send, value({ "ch/01/send/03/level": 0, "ch/01/send/03/on": false })),
    "0 dB, send off",
  );
});
