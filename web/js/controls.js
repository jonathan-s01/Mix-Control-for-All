// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// Builds the controls: real sliders, buttons and lists, so every screen reader, switch and
// keyboard already knows how to use them.

import { stripLabel, stripValue } from "./pages.js";
import { EntryError, parseEntry, speakMeter, speakValue, stepValue } from "./values.js";

/** Makes an element: attributes (on... adds a listener, false leaves it out), then contents. */
export function el(tag, attrs = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (v !== false && v !== null && v !== undefined) e.setAttribute(k, v === true ? "" : v);
  }
  e.append(...children.filter((c) => c !== null && c !== undefined && c !== false));
  return e;
}

const capital = (s) => s[0].toUpperCase() + s.slice(1);

/**
 * Opens a dialog and waits for it to close. `setup(dialog, close)` fills it in. The browser
 * keeps focus inside and puts it back afterwards; Escape closes with undefined.
 */
function openDialog(title, setup) {
  return new Promise((resolve) => {
    let result;
    const d = el("dialog", { "aria-labelledby": "dialog-title" }, el("h2", { id: "dialog-title" }, title));
    const close = (r) => {
      result = r;
      d.close();
    };
    d.addEventListener("close", () => {
      d.remove();
      resolve(result);
    });
    setup(d, close);
    document.body.append(d);
    d.showModal();
  });
}

/** Asks before a dangerous action. Focus starts on Cancel. */
export function confirmDialog(text) {
  return openDialog("Are you sure?", (d, close) => {
    d.setAttribute("role", "alertdialog");
    d.setAttribute("aria-describedby", "dialog-text");
    d.append(
      el("p", { id: "dialog-text" }, text),
      el(
        "div",
        { class: "row" },
        el("button", { type: "button", autofocus: true, onclick: () => close(false) }, "Cancel"),
        el("button", { type: "button", class: "primary", onclick: () => close(true) }, "Confirm"),
      ),
    );
  });
}

/** Asks for a line of text. Resolves to the text, or undefined if cancelled. */
export function askText(title, label, initial = "") {
  return openDialog(title, (d, close) => {
    const input = el("input", { id: "ask", autocomplete: "off", autofocus: true });
    input.value = initial;
    d.append(
      el(
        "form",
        {
          onsubmit: (e) => {
            e.preventDefault();
            close(input.value.trim() || undefined);
          },
        },
        el("label", { for: "ask" }, label),
        input,
        el(
          "div",
          { class: "row" },
          el("button", { type: "button", onclick: () => close() }, "Cancel"),
          el("button", { type: "submit", class: "primary" }, "OK"),
        ),
      ),
    );
  });
}

const EXAMPLES = {
  db: "For example -6, or 2.5.",
  pan: "For example L30, right 50, or centre.",
  percent: "For example 50.",
  hz: "For example 440, or 1.5 kHz.",
  ms: "For example 250.",
  none: "",
};

/** Makes controls for one device. `app` has the client, the announcer and the settings. */
export class Controls {
  constructor(app, device) {
    this.app = app;
    this.device = device;
    this.tree = app.client.trees.get(device);
    /** Path to the functions that redraw whatever shows it. */
    this.watchers = new Map();
  }

  value(path) {
    return this.app.client.values.get(`${this.device}:${path}`);
  }

  text(def) {
    const v = this.value(def.path);
    return v === undefined ? "value not known yet" : speakValue(def, v, this.app.settings.short);
  }

  /** Runs `draw` now and whenever one of the parameters changes. */
  watch(paths, draw) {
    for (const p of paths) {
      if (!p) continue;
      if (!this.watchers.has(p)) this.watchers.set(p, []);
      this.watchers.get(p).push(draw);
    }
    draw();
  }

  changed(path) {
    for (const draw of this.watchers.get(path) ?? []) draw();
  }

  async set(def, value) {
    if (value === undefined) return false;
    try {
      return await this.app.client.set(`${this.device}:${def.path}`, value, confirmDialog);
    } catch (e) {
      this.app.announcer.say(e.message, { urgent: true });
      return false;
    }
  }

  async trigger(def) {
    try {
      const done = await this.app.client.trigger(`${this.device}:${def.path}`, confirmDialog);
      if (done) this.app.announcer.say(`${def.name}: done.`);
    } catch (e) {
      this.app.announcer.say(e.message, { urgent: true });
    }
  }

  /** Switches between on and off. `speak` says the new state, for when no button shows it. */
  async toggle(def, speak) {
    const v = this.value(def.path);
    if (typeof v !== "boolean") {
      this.app.announcer.say(`${def.name}, value not known yet`);
    } else if ((await this.set(def, !v)) && speak) {
      this.app.announcer.say(`${def.name}, ${this.text(def)}`, { key: def.path });
    }
  }

  step(def, steps, size, speak) {
    const v = this.value(def.path);
    const next = v === undefined ? undefined : stepValue(def, v, steps, size);
    if (next !== undefined) this.set(def, next);
    if (speak) this.app.announcer.say(this.text(def), { key: def.path });
  }

  /** Asks for a typed value, for example "-6 dB" (spec 8.3). */
  async enter(def) {
    const done = await openDialog(def.name, (d, close) => {
      const isText = def.kind === "text";
      const example = isText ? "" : def.has_off ? "For example -6, or off." : EXAMPLES[def.unit];
      const error = el("p", { id: "entry-error", role: "alert", class: "error" });
      const input = el("input", {
        id: "entry",
        autocomplete: "off",
        autocapitalize: "off",
        autofocus: true,
        maxlength: isText && def.max_len,
        "aria-describedby": "entry-hint entry-error",
      });
      if (isText) input.value = this.value(def.path) ?? "";
      const submit = (e) => {
        e.preventDefault();
        try {
          close({ value: parseEntry(def, input.value) });
        } catch (x) {
          if (!(x instanceof EntryError)) throw x;
          input.setAttribute("aria-invalid", "true");
          error.textContent = x.message;
          input.select();
        }
      };
      d.append(
        el(
          "form",
          { onsubmit: submit },
          el("label", { for: "entry" }, "New value"),
          input,
          el("p", { id: "entry-hint" }, `Now ${this.text(def)}. ${example}`),
          error,
          el(
            "div",
            { class: "row" },
            el("button", { type: "button", onclick: () => close() }, "Cancel"),
            el("button", { type: "submit", class: "primary" }, "Set"),
          ),
        ),
      );
    });
    if (done && (await this.set(def, done.value))) {
      this.app.announcer.say(`${def.name}, ${this.text(def)}`, { key: def.path });
    }
  }

  async speakMeter(strip) {
    try {
      this.app.announcer.say(speakMeter(strip.name, await this.app.client.meterPeak(`${this.device}:${strip.meter}`)));
    } catch (e) {
      this.app.announcer.say(`${strip.name}: ${e.message}`);
    }
  }

  /**
   * A slider with step buttons and a button to type a value. Arrow keys move one fine step and
   * Page Up, Page Down or Shift with an arrow one coarse step. Home and End do nothing on a
   * level: one key should not send a channel to full. `words` overrides what it says, `keys`
   * adds keys, and `only` leaves out the buttons.
   */
  slider(def, { label = def.name, words = () => this.text(def), keys = {}, watch = [], only = false } = {}) {
    const fine = def.steps?.fine ?? (def.kind === "level" ? 0.5 : 1);
    const { min, max } = def.range;
    // One step below the bottom is off.
    const floor = def.has_off ? min - fine : min;
    const input = el("input", {
      type: "range",
      min: floor,
      max,
      step: "any",
      "data-key": def.path,
      "aria-label": label,
      "aria-keyshortcuts": Object.keys(keys).concat("Enter").join(" "),
      oninput: () => {
        const n = Number(input.value);
        const snapped = Math.min(max, Math.round((n - min) / fine) * fine + min);
        this.set(def, def.has_off && n < min - fine / 2 ? null : Math.max(min, snapped));
      },
      onkeydown: (e) => {
        if (e.ctrlKey || e.altKey || e.metaKey) return;
        const up = { ArrowUp: 1, ArrowRight: 1, PageUp: 1, ArrowDown: -1, ArrowLeft: -1, PageDown: -1 }[e.key];
        const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
        if (up) this.step(def, up, e.shiftKey || e.key.startsWith("Page") ? "coarse" : "fine");
        else if (key === "Enter") this.enter(def);
        else if (keys[key]) keys[key]();
        else if (!(def.kind === "level" && (key === "Home" || key === "End"))) return;
        e.preventDefault();
      },
    });
    const shown = el("span", { class: "value" });
    const button = (sign, word, n) =>
      el(
        "button",
        {
          type: "button",
          class: "step",
          "data-key": `${def.path} ${word}`,
          "aria-label": `${label} ${word}`,
          onclick: () => this.step(def, n, "fine", true),
        },
        sign,
      );
    const type =
      !only &&
      el(
        "button",
        { type: "button", class: "type", "data-key": `${def.path} type`, onclick: () => this.enter(def) },
        shown,
      );
    this.watch([def.path, ...watch], () => {
      const v = this.value(def.path);
      // Until the value is known, the middle looks less like a real setting than an end does.
      input.value = v === undefined ? (min + max) / 2 : (v ?? floor);
      input.setAttribute("aria-valuetext", words());
      shown.textContent = this.text(def);
      if (type) type.setAttribute("aria-label", `${this.text(def)}, type a value for ${label}`);
    });
    const [down, up] = def.unit === "pan" ? ["left", "right"] : ["down", "up"];
    return el(
      "div",
      { class: "slider" },
      !only && button("−", down, -1),
      input,
      !only && button("+", up, 1),
      type || el("span", { "aria-hidden": "true" }, shown),
    );
  }

  /** A button that stays pressed, for switches whose name says what pressed means. */
  pressed(def, title, name, kind) {
    const b = el(
      "button",
      { type: "button", class: `switch ${kind}`, "data-key": def.path, onclick: () => this.toggle(def) },
      title,
      el("span", { class: "hidden" }, ` ${name}`),
    );
    this.watch([def.path], () => b.setAttribute("aria-pressed", String(this.value(def.path) === true)));
    return b;
  }

  /** Any parameter as its natural control. */
  control(def) {
    if (def.kind === "trigger") {
      return el("button", { type: "button", "data-key": def.path, onclick: () => this.trigger(def) }, def.name);
    }
    if (def.kind === "meter" || def.readonly) return this.reading(def);
    if (def.kind === "toggle") return this.switch(def);
    if (def.kind === "enum" || def.kind === "color") return this.list(def);
    if (def.range && (def.kind === "level" || def.kind === "number")) {
      return el("div", { class: "field" }, el("span", { "aria-hidden": "true" }, def.name), this.slider(def));
    }
    const b = el("button", { type: "button", "data-key": def.path, onclick: () => this.enter(def) });
    this.watch([def.path], () => (b.textContent = `${def.name}: ${this.text(def)}`));
    return b;
  }

  /** A value that can only be read. */
  reading(def) {
    const p = el("p", { "data-key": def.path });
    this.watch([def.path], () => (p.textContent = `${def.name}: ${this.text(def)}`));
    return p;
  }

  /** On and off as a pressed button. Anything else, such as locked, says its state in words. */
  switch(def) {
    const l = def.toggle_labels;
    if (!l || (l.on === "on" && l.off === "off")) return this.pressed(def, def.name, "", "on");
    const b = el("button", { type: "button", "data-key": def.path, onclick: () => this.toggle(def, true) });
    this.watch([def.path], () => (b.textContent = `${def.name}: ${this.text(def)}`));
    return b;
  }

  list(def) {
    const s = el(
      "select",
      { "data-key": def.path, onchange: () => this.set(def, s.value).then((ok) => ok || draw()) },
      ...def.options.map((o) => el("option", { value: o.key }, capital(o.label))),
    );
    const draw = () => {
      s.value = this.value(def.path) ?? "";
    };
    this.watch([def.path], draw);
    return el("label", { class: "field" }, def.name, s);
  }

  /**
   * A channel strip (spec 8.2). Compact strips are one slider whose value includes mute and
   * solo, with a key for each action; full strips have a control for each part.
   */
  strip(strip, compact, href) {
    const def = (p) => p && this.tree.param(p);
    const [fader, mute, sendOn, solo, pan] = ["fader", "mute", "sendOn", "solo", "pan"].map((k) => def(strip[k]));
    const label = stripLabel(strip);
    const heading = el("h2", {}, href ? el("a", { href, "data-key": `${strip.id} link` }, label) : label);
    const row = el("li", { class: "strip", "data-strip": strip.id }, heading);
    const keys = {};
    if (mute) keys.m = () => this.toggle(mute, true);
    if (sendOn) keys.m = () => this.toggle(sendOn, true);
    if (solo) keys.s = () => this.toggle(solo, true);
    if (strip.meter) keys.v = () => this.speakMeter(strip);
    if (pan) {
      keys.l = () => this.step(pan, -1, "coarse", true);
      keys.r = () => this.step(pan, 1, "coarse", true);
    }
    keys.j = () => this.neighbour(row, 1);
    keys.k = () => this.neighbour(row, -1);
    if (fader) {
      row.append(
        this.slider(fader, {
          label: compact ? label : `${strip.name} level`,
          words: () => stripValue(this.tree, strip, (p) => this.value(p), this.app.settings.short),
          watch: [strip.mute, strip.sendOn, strip.solo],
          keys,
          only: compact,
        }),
      );
    }
    const buttons = el("div", { class: "row" });
    if (!compact || !fader) {
      if (mute) buttons.append(this.pressed(mute, "Mute", strip.name, "mute"));
      if (sendOn) buttons.append(this.pressed(sendOn, "Send on", strip.name, "on"));
      if (solo) buttons.append(this.pressed(solo, "Solo", strip.name, "solo"));
      if (strip.meter) {
        const speak = () => this.speakMeter(strip);
        const name = el("span", { class: "hidden" }, ` ${strip.name}, speak peak level`);
        buttons.append(
          el("button", { type: "button", "data-key": `${strip.id} meter`, onclick: speak }, "Meter", name),
        );
      }
    } else {
      // Shown for people who can see; the slider already says it.
      const state = el("p", { class: "state", "aria-hidden": "true" });
      this.watch([strip.mute, strip.sendOn, strip.solo], () => {
        const s = stripValue(this.tree, { ...strip, fader: undefined }, (p) => this.value(p));
        state.textContent = s && capital(s);
      });
      buttons.append(state);
    }
    if (buttons.childNodes.length) row.append(buttons);
    if (pan && !compact) {
      row.append(el("div", { class: "field" }, el("span", { "aria-hidden": "true" }, "Pan"), this.slider(pan)));
    }
    return row;
  }

  /** Moves to the same slider on the next or previous strip. */
  neighbour(row, by) {
    const all = [...document.querySelectorAll("[data-strip]")].filter((r) => r.querySelector(".slider"));
    const next = all[all.indexOf(row) + by];
    if (next) next.querySelector("input[type=range]").focus();
    else this.app.announcer.say(by > 0 ? "Last strip." : "First strip.");
  }
}
