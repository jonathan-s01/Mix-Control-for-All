// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// Which pages a device has and which strips are on them. The mixer pages match the iPad app
// (sb-ffi/src/panel.rs). Devices that are not mixers get one page for each top-level group.

import { speakValue } from "./values.js";

const CATEGORY = {
  ch: "channel",
  auxin: "aux in",
  fxrtn: "FX return",
  bus: "bus",
  mtx: "matrix",
  dca: "DCA",
  mutegroup: "mute group",
};
const METERED = ["ch", "auxin", "fxrtn", "bus", "mtx", "main"];
const MIXER = [
  ["inputs", "Inputs", ["ch"]],
  ["aux-fx", "Aux and FX", ["auxin", "fxrtn"]],
  ["buses", "Buses", ["bus"]],
  ["matrix", "Matrix", ["mtx"]],
  ["main", "Main", ["main"]],
  ["dca", "DCAs", ["dca"]],
  ["mute-groups", "Mute groups", ["mutegroup"]],
];
const COVERED = new Set(MIXER.flatMap(([, , cats]) => cats));

/** "channel 1" for ch/01, "main stereo" for main/st. */
export function numberLabel(group) {
  if (group === "main/st") return "main stereo";
  if (group === "main/m") return "main mono";
  const [cat, n] = group.split("/");
  return /^\d+$/.test(n ?? "") ? `${CATEGORY[cat] ?? cat} ${Number(n)}` : group;
}

function meterFor(group) {
  const [cat, n] = group.split("/");
  return METERED.includes(cat) && n ? `${cat}/${n}` : null;
}

/** A strip's heading: its name and number, or just one if they are the same. */
export function stripLabel(s) {
  return s.name.toLowerCase() === s.number.toLowerCase() ? s.name : `${s.name}, ${s.number}`;
}

/** The strip for a group such as ch/01, or null if there is no such group. */
export function stripFor(tree, path) {
  const g = tree.group(path);
  if (!g) return null;
  const toggle = g.roles.mute ?? tree.paramsOf(path).find((p) => p.kind === "toggle")?.path;
  return {
    id: path,
    name: g.name,
    number: numberLabel(path),
    fader: g.roles.fader,
    mute: toggle,
    solo: g.roles.solo,
    pan: g.roles.pan,
    meter: meterFor(path),
    details: path,
  };
}

/** A send as a strip: `name` and `number` say what the send goes to, or comes from. */
function sendStrip(tree, send, name, number, meterOf) {
  const has = (p) => (tree.param(p) ? p : undefined);
  return { id: send, name, number, fader: has(`${send}/level`), sendOn: has(`${send}/on`), meter: meterFor(meterOf) };
}

/**
 * Every page of a device: {id, title, strips} for mixer pages, {id, title, scenes: true} for
 * scenes, or {id, title, group} for a plain list of controls.
 */
export function pages(tree) {
  const out = [];
  const strips = (cat) => tree.children(cat).map((g) => stripFor(tree, g.path));
  for (const [id, title, cats] of MIXER) {
    const s = cats.flatMap(strips);
    if (s.length) out.push({ id, title, strips: s });
  }
  for (const g of tree.children(null)) {
    if (g.kind === "scene_list") out.push({ id: "scenes", title: g.name, scenes: true });
    else if (!COVERED.has(g.path)) out.push({ id: `group-${g.path}`, title: g.name, group: g.path });
  }
  for (const bus of tree.children("bus")) {
    const n = bus.path.split("/")[1];
    const s = ["ch", "auxin", "fxrtn"]
      .flatMap((cat) => tree.children(cat))
      .filter((g) => tree.param(`${g.path}/send/${n}/level`))
      .map((g) => sendStrip(tree, `${g.path}/send/${n}`, g.name, numberLabel(g.path), g.path));
    if (s.length) out.push({ id: `sends-bus-${n}`, title: `Sends to ${bus.name}`, strips: s, sends: true });
  }
  return out;
}

/** A strip's sends to every bus. */
export function sendsOf(tree, path) {
  return tree.children(`${path}/send`).map((g) => {
    const bus = `bus/${g.path.split("/").pop()}`;
    return sendStrip(tree, g.path, tree.group(bus)?.name ?? numberLabel(bus), numberLabel(bus), path);
  });
}

/**
 * What a strip's fader says: the level, then anything that needs attention, for example
 * "minus 6 dB, muted". `value(path)` gives the current value.
 */
export function stripValue(tree, strip, value, short) {
  const parts = [];
  const level = strip.fader && value(strip.fader);
  if (strip.fader) parts.push(level === undefined ? "value not known yet" : speakValue(tree.param(strip.fader), level, short));
  if (strip.mute && value(strip.mute) === true) parts.push("muted");
  if (strip.sendOn && value(strip.sendOn) === false) parts.push("send off");
  if (strip.solo && value(strip.solo) === true) parts.push("soloed");
  return parts.join(", ");
}
