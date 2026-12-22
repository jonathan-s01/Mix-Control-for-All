// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// The EQ graph and the compressor and gate curves in a dashboard. The server works out every
// curve and sentence (sb-panel eq_view and dynamics_view, the same as the iPad app); this draws
// them. The picture is a convenience: every band and setting also has its own controls, the
// whole picture is spoken as one sentence, and the graph itself is one slider that moves the
// selected band, so nothing needs dragging.

import { splitTarget } from "./dashlayout.js";

const SVG = "http://www.w3.org/2000/svg";

/** An SVG element with attributes. */
function svg(tag, attrs = {}, ...kids) {
  const e = document.createElementNS(SVG, tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, String(v));
  e.append(...kids);
  return e;
}

// The EQ plot, in the units of the drawing: log frequency 20 Hz to 20 kHz across, plus and
// minus 18 dB up.
export const EQ_BOX = { x: 52, y: 12, w: 520, h: 232, range: 18 };
const EQ_TICKS = [[20, "20"], [50, "50"], [100, "100"], [200, "200"], [500, "500"], [1000, "1k"], [2000, "2k"], [5000, "5k"], [10000, "10k"], [20000, "20k"]];

/** Where a frequency in Hz sits across the plot, 0 to 1. */
export const freqPosition = (hz) => Math.log(hz / 20) / Math.log(1000);

/** Vertical position in the drawing for a gain in dB, clamped to the plot. */
export function gainY(db, box = EQ_BOX) {
  const c = Math.max(-box.range, Math.min(box.range, db));
  return box.y + box.h * (0.5 - c / (2 * box.range));
}

/** The response as an SVG path from the 96 points the server sends. */
export function curvePath(curve, box = EQ_BOX) {
  const n = curve.length;
  return curve.map((db, i) => `${i ? "L" : "M"}${(box.x + (box.w * i) / Math.max(n - 1, 1)).toFixed(1)} ${gainY(db, box).toFixed(1)}`).join(" ");
}

/** The drawing of an EQ view. Bands are numbered dots; an EQ that is off has a dashed curve and says so. */
export function eqDrawing(view, selected) {
  const b = EQ_BOX;
  const root = svg("svg", { viewBox: `0 0 ${b.x + b.w + 16} ${b.y + b.h + 36}`, class: "graph-svg", "aria-hidden": "true", focusable: "false" });
  const grid = svg("g", { class: "g-grid" });
  for (const [hz] of EQ_TICKS) {
    const x = b.x + b.w * freqPosition(hz);
    grid.append(svg("line", { x1: x, y1: b.y, x2: x, y2: b.y + b.h }));
  }
  for (const db of [-12, -6, 6, 12]) grid.append(svg("line", { x1: b.x, y1: gainY(db), x2: b.x + b.w, y2: gainY(db) }));
  root.append(grid, svg("line", { class: "g-zero", x1: b.x, y1: gainY(0), x2: b.x + b.w, y2: gainY(0) }), svg("rect", { class: "g-frame", x: b.x, y: b.y, width: b.w, height: b.h, fill: "none" }));
  for (const [hz, name] of EQ_TICKS) {
    if ([100, 1000, 10000].includes(hz) || b.w > 400) root.append(svg("text", { class: "g-label", x: b.x + b.w * freqPosition(hz), y: b.y + b.h + 22, "text-anchor": "middle" }, name));
  }
  for (const db of [-12, 0, 12]) root.append(svg("text", { class: "g-label", x: b.x - 8, y: gainY(db) + 5, "text-anchor": "end" }, db > 0 ? `+${db}` : String(db)));
  root.append(svg("path", { class: `g-curve${view.on ? "" : " off"}`, d: curvePath(view.curve), fill: "none" }));
  if (!view.on) root.append(svg("text", { class: "g-label strong", x: b.x + b.w / 2, y: b.y + 22, "text-anchor": "middle" }, "EQ OFF"));
  view.bands.forEach((band, i) => {
    const x = b.x + b.w * band.x;
    const y = gainY(band.gain_db);
    if (i === selected) root.append(svg("circle", { class: "g-ring", cx: x, cy: y, r: 20, fill: "none" }));
    root.append(svg("circle", { class: "g-dot", cx: x, cy: y, r: 15 }), svg("text", { class: "g-dot-text", x, y: y + 5, "text-anchor": "middle" }, String(band.index)));
  });
  return root;
}

export const DYN_BOX = { x: 52, y: 12, size: 230, floor: -60 };

/** The transfer curve drawing: input across, output up, the one-to-one line, the curve, and the threshold marked T. */
export function dynDrawing(view) {
  const b = DYN_BOX;
  const top = Math.max(0, Math.ceil(Math.max(...view.curve_out)));
  const x = (db) => b.x + (b.size * (db - b.floor)) / -b.floor;
  const y = (db) => b.y + b.size - (b.size * (Math.max(b.floor, Math.min(top, db)) - b.floor)) / (top - b.floor);
  const root = svg("svg", { viewBox: `0 0 ${b.x + b.size + 16} ${b.y + b.size + 36}`, class: "graph-svg dyn", "aria-hidden": "true", focusable: "false" });
  const grid = svg("g", { class: "g-grid" });
  for (const db of [-40, -20]) {
    grid.append(svg("line", { x1: x(db), y1: b.y, x2: x(db), y2: b.y + b.size }), svg("line", { x1: b.x, y1: y(db), x2: b.x + b.size, y2: y(db) }));
  }
  root.append(grid, svg("rect", { class: "g-frame", x: b.x, y: b.y, width: b.size, height: b.size, fill: "none" }), svg("line", { class: "g-unity", x1: x(-60), y1: y(-60), x2: x(0), y2: y(0) }));
  for (const db of [-60, -40, -20, 0]) {
    root.append(svg("text", { class: "g-label", x: x(db), y: b.y + b.size + 22, "text-anchor": "middle" }, String(db)), svg("text", { class: "g-label", x: b.x - 8, y: y(db) + 5, "text-anchor": "end" }, String(db)));
  }
  const tx = x(Math.max(-60, Math.min(0, view.threshold_db)));
  root.append(svg("line", { class: "g-threshold", x1: tx, y1: b.y, x2: tx, y2: b.y + b.size }), svg("text", { class: "g-label strong", x: tx + 6, y: b.y + 18 }, "T"));
  const d = view.curve_in.map((inp, i) => `${i ? "L" : "M"}${x(inp).toFixed(1)} ${y(view.curve_out[i]).toFixed(1)}`).join(" ");
  root.append(svg("path", { class: `g-curve${view.on ? "" : " off"}`, d, fill: "none" }));
  if (!view.on) root.append(svg("text", { class: "g-label strong", x: b.x + b.size / 2, y: b.y + 22, "text-anchor": "middle" }, "OFF"));
  return root;
}

/**
 * The strip and section a graph node is bound to: "x32-main:ch/01/eq/on" is the EQ of ch/01,
 * and ".../dyn/on" or ".../gate/on" the compressor or gate. Null if it is bound to neither.
 */
export function graphPlace(target) {
  const parts = splitTarget(target);
  if (!parts) return null;
  const [device, path] = parts;
  for (const [leaf, section] of [["/eq", "eq"], ["/dyn", "dyn"], ["/gate", "gate"]]) {
    const i = path.indexOf(leaf);
    if (i > 0 && (path.length === i + leaf.length || path[i + leaf.length] === "/")) return { device, strip: path.slice(0, i), section };
  }
  return null;
}

const HELP_EQ = "Keys: up and down change the gain of the chosen band, left and right its frequency, comma and full stop its width, T its type, open and close bracket choose another band, O turns the EQ on or off, Enter types an exact gain. Shift makes bigger steps.";
const HELP_DYN = "Keys: up and down change the threshold, left and right the ratio or range, O turns it on or off, Enter types an exact threshold. Shift makes bigger steps.";

/**
 * Builds the node. `page` is the DashboardPage (for controls and the announcer); `n` the
 * resolved node; `heading` a function that gives the heading level. Returns the element, or
 * null if the node is not bound to a strip's EQ, compressor or gate.
 */
export function drawGraph(page, n, place, level) {
  const { app } = page;
  const controls = page.controlsFor(place.device);
  const tree = app.client.trees.get(place.device);
  if (!tree) return null;
  const e = page.box(n, "div", "graph");
  const label = n.label || (place.section === "eq" ? "Equaliser" : place.section === "gate" ? "Gate" : "Compressor");
  const id = `g-${n.id}`.replace(/[^\w-]/g, "_");
  e.append(Object.assign(document.createElement(`h${level}`), { className: "dash-heading", id: `${id}-h`, textContent: label }));
  const picture = el("div", { class: "graph-pic" });
  const focus = el("div", { class: "graph-focus", role: "slider", tabindex: "0", "aria-labelledby": `${id}-h`, "aria-describedby": `${id}-help`, "data-key": `graph ${n.id}` });
  const summary = el("p", { class: "graph-summary", id: `${id}-s` });
  const help = el("p", { class: "hint", id: `${id}-help` }, place.section === "eq" ? HELP_EQ : HELP_DYN);
  const rows = el("div", { class: "graph-rows" });
  const top = el("div", { class: "row" });
  focus.append(picture);
  e.append(top, focus, summary, help, rows);

  let view = null;
  let selected = 0;
  let busy = false;
  let dirty = false;
  const def = (path) => (path ? tree.param(path) : undefined);
  const say = (text) => text && app.announcer.say(text, { key: `graph ${n.id}` });
  const band = () => view.bands[Math.min(selected, view.bands.length - 1)];

  const draw = () => {
    if (!view) return;
    picture.replaceChildren(place.section === "eq" ? eqDrawing(view, Math.min(selected, view.bands.length - 1)) : dynDrawing(view));
    summary.textContent = view.summary;
    if (place.section === "eq") {
      const g = def(band().gain_path);
      focus.setAttribute("aria-valuemin", g?.range?.min ?? -15);
      focus.setAttribute("aria-valuemax", g?.range?.max ?? 15);
      focus.setAttribute("aria-valuenow", band().gain_db);
      focus.setAttribute("aria-valuetext", `${view.summary} Adjusting band ${band().index}.`);
    } else {
      const thr = def(view.controls.find((c) => c.path.endsWith("/thr"))?.path);
      focus.setAttribute("aria-valuemin", thr?.range?.min ?? -60);
      focus.setAttribute("aria-valuemax", thr?.range?.max ?? 0);
      focus.setAttribute("aria-valuenow", view.threshold_db);
      focus.setAttribute("aria-valuetext", view.summary);
    }
  };

  const refresh = async () => {
    if (busy) {
      dirty = true;
      return;
    }
    busy = true;
    try {
      do {
        dirty = false;
        const r = await app.client.dashGraph(place.device, place.strip, place.section);
        view = r.view;
        if (view) draw();
      } while (dirty);
    } catch {
      // The connection is gone; the page says so elsewhere.
    } finally {
      busy = false;
    }
  };

  const step = (path, steps, shift) => {
    const d = def(path);
    if (d) controls.step(d, steps, shift ? "coarse" : "fine", false);
  };
  const leafPath = (leaf) => view?.controls.find((c) => c.path.endsWith(`/${leaf}`))?.path;

  // After a key changes something, the new band or setting is spoken once it has arrived.
  let spokeFor = 0;
  focus.addEventListener("keydown", (ev) => {
    spokeFor = Date.now();
    if (!view || ev.ctrlKey || ev.altKey || ev.metaKey) return;
    const key = ev.key.length === 1 ? ev.key.toLowerCase() : ev.key;
    const up = { ArrowUp: 1, ArrowDown: -1 }[key];
    const side = { ArrowRight: 1, ArrowLeft: -1 }[key];
    if (place.section === "eq") {
      const b = band();
      const count = view.bands.length;
      const pick = (i) => {
        selected = (i + count) % count;
        draw();
        say(view.bands[selected].summary);
      };
      if (up) step(b.gain_path, up, ev.shiftKey);
      else if (side) step(b.freq_path, side, ev.shiftKey);
      else if (key === "." && b.q_path) step(b.q_path, 1, ev.shiftKey);
      else if (key === "," && b.q_path) step(b.q_path, -1, ev.shiftKey);
      else if (key === "t" && b.type_path) step(b.type_path, 1, false);
      else if (key === "]" || key === "PageDown") pick(selected + 1);
      else if (key === "[" || key === "PageUp") pick(selected - 1);
      else if (key === "o" && view.on_path) controls.toggle(def(view.on_path), true);
      else if (key === "Enter") controls.enter(def(b.gain_path));
      else return;
    } else {
      const second = leafPath(place.section === "gate" ? "range" : "ratio");
      if (up) step(leafPath("thr"), up, ev.shiftKey);
      else if (side && second) step(second, side, ev.shiftKey);
      else if (key === "o" && view.on_path) controls.toggle(def(view.on_path), true);
      else if (key === "Enter") controls.enter(def(leafPath("thr")));
      else return;
    }
    ev.preventDefault();
  });

  // The controls for each band or setting, so nothing depends on the graph.
  const buildRows = () => {
    rows.replaceChildren();
    if (view.on_path) top.append(controls.pressed(def(view.on_path), label, "", "on"));
    if (place.section === "eq") {
      const list = el("ol", { class: "graph-bands" });
      view.bands.forEach((b, i) => {
        const inner = el("div", { class: "controls" });
        for (const p of [b.type_path, b.freq_path, b.gain_path, b.q_path]) if (def(p)) inner.append(controls.control(def(p)));
        const detailsEl = el(
          "details",
          {},
          el("summary", { "data-key": `graph ${n.id} band ${b.index}`, onclick: () => ((selected = i), draw()) }, `Band ${b.index}, edit`),
          inner,
        );
        const text = el("p", { class: "band-summary" });
        list.append(el("li", {}, text, detailsEl));
        controls.watch([b.freq_path, b.gain_path, b.q_path, b.type_path], () => {
          const cur = view?.bands[i];
          text.textContent = cur ? cur.summary : b.summary;
        });
      });
      rows.append(list);
    } else {
      const inner = el("div", { class: "controls" });
      for (const c of view.controls) if (def(c.path)) inner.append(controls.control(def(c.path)));
      rows.append(el("details", {}, el("summary", { "data-key": `graph ${n.id} settings` }, `${label} settings`), inner));
    }
  };

  refresh().then(() => {
    if (!view) {
      e.replaceChildren(el("p", { class: "unavailable" }, `${label}: not available on this device.`));
      return;
    }
    buildRows();
    const paths = [view.on_path, ...(view.controls ?? []).map((c) => c.path), ...(view.bands ?? []).flatMap((b) => [b.type_path, b.freq_path, b.gain_path, b.q_path])].filter(Boolean);
    controls.watch(paths, () => {
      refresh().then(() => {
        if (view && Date.now() - spokeFor < 1500) {
          spokeFor = 0;
          say(place.section === "eq" ? band().summary : view.summary);
        }
      });
    });
  });
  return e;
}

function el(tag, attrs = {}, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (v !== false && v !== null && v !== undefined) e.setAttribute(k, v === true ? "" : v);
  }
  e.append(...kids);
  return e;
}
