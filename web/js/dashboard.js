// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// Dashboards in the browser (spec/dashboards.md). The server resolves a view with the same
// code the apps use, so layouts, themes and rules agree everywhere. This draws what comes
// back and operates it. Reading order is the order of the tree, and nothing here changes it.

import { Controls, confirmDialog, el } from "./controls.js";
import {
  baseId,
  bankText,
  coerce,
  itemNumber,
  itemPath,
  meterIdOf,
  rem,
  sizeOf,
  sourceKey,
  splitTarget,
  themeVars,
  weightOf,
} from "./dashlayout.js";
import { numberLabel, stripFor } from "./pages.js";
import { drawGraph, graphPlace } from "./graphs.js";
import { speakMeter } from "./values.js";

/** How long to wait after a value changes before asking the server for the view again. */
const SETTLE_MS = 400;
/** How often rules are checked, for dashboards that have rules. */
const RULE_MS = 500;

/** The heading level at a depth: the page title is level 1, so the first is 2. */
const heading = (depth) => Math.min(2 + depth, 6);

/** What a person has chosen on a dashboard, kept while they move around the app. */
export function dashState(app, key) {
  app.dash ??= new Map();
  if (!app.dash.has(key)) app.dash.set(key, { vars: new Map(), pages: {}, inited: false });
  return app.dash.get(key);
}

/**
 * One dashboard on screen. `where` is {source, screen, view}. `go(screen, view)` moves to
 * another view, `title(text)` names the page, and `host` is the element to fill.
 */
export class DashboardPage {
  constructor(app, { source, screen, view, go, title, host, themes }) {
    this.app = app;
    this.source = source;
    this.screen = screen;
    this.view = view;
    this.go = go;
    this.setTitle = title;
    this.host = host;
    this.themes = themes;
    this.key = sourceKey(source);
    this.state = dashState(app, this.key);
    this.controls = new Map();
    this.watchedVars = new Map();
    this.last = "";
    this.stopped = false;
  }

  get theme() {
    return this.themeOverride ?? this.app.settings.dashTheme ?? "";
  }

  async start() {
    this.status = el("p", { role: "status" }, "Loading the dashboard.");
    this.host.replaceChildren(this.status);
    await this.refresh();
    clearInterval(this.ruleTimer);
    if (this.outline?.has_rules && !this.stopped) this.ruleTimer = setInterval(() => this.refresh(), RULE_MS);
  }

  stop() {
    this.stopped = true;
    clearTimeout(this.soon);
    clearInterval(this.ruleTimer);
  }

  /** Ask again shortly: a value changed, so a label, a rule or what is visible may have. */
  refreshSoon() {
    if (this.stopped) return;
    // One request after a burst of changes, not one that keeps being put off.
    if (this.soon) return;
    this.soon = setTimeout(() => {
      this.soon = null;
      this.refresh();
    }, SETTLE_MS);
  }

  /** The variables the server does not already hold. */
  localVars() {
    const shared = new Set((this.outline?.variables ?? []).filter((v) => v.scope === "shared").map((v) => v.name));
    return Object.fromEntries([...this.state.vars].filter(([k]) => !shared.has(k)));
  }

  isShared(name) {
    return (this.outline?.variables ?? []).some((v) => v.name === name && v.scope === "shared");
  }

  value(name) {
    return this.isShared(name) ? this.app.client.sharedVars.get(name) : this.state.vars.get(name);
  }

  setVar(name, value) {
    value = coerce(value);
    if (this.isShared(name)) this.app.client.setShared(name, value);
    else this.state.vars.set(name, value);
    for (const fn of this.watchedVars.get(name) ?? []) fn();
    this.refreshSoon();
  }

  /** Runs `fn` now and whenever a variable changes. */
  watchVar(name, fn) {
    if (!this.watchedVars.has(name)) this.watchedVars.set(name, []);
    this.watchedVars.get(name).push(fn);
    fn();
  }

  varsChanged(names) {
    for (const n of names) for (const fn of this.watchedVars.get(n) ?? []) fn();
    this.refreshSoon();
  }

  async refresh() {
    if (this.stopped) return;
    if (this.busy) {
      this.again = true;
      return;
    }
    this.busy = true;
    try {
      do {
        this.again = false;
        await this.once();
      } while (this.again && !this.stopped);
    } catch (e) {
      if (!this.stopped) this.showError(e.message);
    } finally {
      this.busy = false;
    }
  }

  async once() {
    const r = await this.app.client.dashView({
      source: this.source,
      theme: this.theme,
      screen: this.screen,
      view: this.view,
      variables: this.localVars(),
      pages: this.state.pages,
    });
    if (this.stopped) return;
    if (r.error) {
      this.showError(r.error);
      return;
    }
    this.outline = r.outline;
    this.issues = r.issues;
    // Asking with no screen or view gets the first; remember which, so the right view is marked.
    this.screen = r.outline.screen;
    this.view = r.outline.view;
    // Declared variables start at their defaults, then the view is asked for again with them.
    if (!this.state.inited) {
      this.state.inited = true;
      this.initVariables();
      this.again = true;
      return;
    }
    this.carryOut(r.effects ?? []);
    const text = JSON.stringify([r.tree, r.outline.theme, r.issues, this.screen, this.view]);
    if (text !== this.last) {
      this.last = text;
      this.draw(r);
    }
  }

  initVariables() {
    const { client } = this.app;
    for (const v of this.outline.variables ?? []) {
      if (v.scope === "shared") {
        if (!client.sharedVars.has(v.name) && client.role !== "viewer") client.setShared(v.name, v.default);
      } else if (!this.state.vars.has(v.name)) {
        this.state.vars.set(v.name, v.default);
      }
    }
  }

  /** What rules did. The server speaks announcements itself, and parameters go through the same checks as a person's change. */
  carryOut(effects) {
    for (const e of effects) {
      if (e.kind === "set") this.setVar(e.name, e.value);
      else if (e.kind === "go_to_view") this.go(this.screen, e.value);
      else if (e.kind === "set_theme") {
        this.themeOverride = e.value;
        this.again = true;
      } else if (e.kind === "set_param") {
        this.app.client.set(e.name, coerce(e.value), confirmDialog).catch((x) => this.app.announcer.say(x.message, { urgent: true }));
      }
    }
  }

  showError(text) {
    this.host.replaceChildren(el("p", { role: "alert", class: "error" }, text));
    this.last = "";
  }

  draw(r) {
    const key = document.activeElement?.dataset?.key;
    this.controls.clear();
    this.watchedVars.clear();
    const theme = r.outline.theme;
    const root = el("div", { class: "dash" });
    for (const [k, v] of Object.entries(themeVars(theme))) root.style.setProperty(k, v);
    if (theme?.colors?.surface) {
      root.style.backgroundColor = theme.colors.surface;
      root.style.color = theme.colors.text;
    }
    if (theme?.animations === false) root.classList.add("still");
    const screen = r.outline.screens.find((s) => s.id === this.screen);
    this.setTitle(`${r.outline.name}${screen?.views.length > 1 ? `, ${screen.views.find((v) => v.id === this.view)?.title ?? ""}` : ""}`);
    const parts = [this.chrome(r.outline, r.issues), this.render(r.tree, 0)].filter(Boolean);
    root.append(...parts);
    this.host.replaceChildren(root);
    if (this.bankPending) {
      this.bankPending = false;
      const text = this.host.querySelector(".banks-text")?.textContent;
      if (text) this.app.announcer.say(text, { key: "bank" });
    }
    if (key) [...this.host.querySelectorAll("[data-key]")].find((e) => e.dataset.key === key)?.focus();
  }

  /** The screens and views to go to, the theme, and anything the checker found. */
  chrome(outline, issues) {
    const bits = [];
    const links = [];
    for (const s of outline.screens) {
      for (const v of s.views) {
        if (outline.screens.length === 1 && s.views.length === 1) continue;
        const here = s.id === this.screen && v.id === this.view;
        const name = outline.screens.length > 1 ? `${s.name}, ${v.title}` : v.title;
        links.push(
          el("li", {}, el("button", { type: "button", "aria-pressed": here ? "true" : "false", "data-key": `dash view ${s.id} ${v.id}`, onclick: () => !here && this.go(s.id, v.id) }, name)),
        );
      }
    }
    if (links.length) bits.push(el("nav", { "aria-label": "Views of this dashboard" }, el("ul", { class: "row" }, ...links)));
    if (this.themes?.length) bits.push(this.themePicker(outline));
    if (issues?.length) {
      bits.push(
        el(
          "details",
          { class: "dash-notes" },
          el("summary", {}, `Checker notes, ${issues.length}`),
          el("ul", {}, ...issues.map((t) => el("li", {}, t))),
        ),
      );
    }
    return bits.length ? el("div", { class: "dash-chrome" }, ...bits) : null;
  }

  themePicker(outline) {
    const select = el(
      "select",
      {
        "data-key": "dash theme",
        onchange: () => {
          this.themeOverride = undefined;
          this.app.settings.dashTheme = select.value;
          this.app.saveSettings();
          this.app.announcer.say(`Theme: ${select.selectedOptions[0].textContent}.`);
          this.refresh();
        },
      },
      el("option", { value: "" }, `This dashboard's own theme (${outline.theme?.name ?? "default"})`),
      ...this.themes.map((t) => el("option", { value: t.id }, t.name)),
    );
    select.value = this.theme;
    return el("label", { class: "field" }, "Theme", select);
  }

  // Drawing the tree.

  controlsFor(device) {
    if (!this.controls.has(device)) this.controls.set(device, new Controls(this.app, device));
    return this.controls.get(device);
  }

  /** Called when a value changes, so whatever shows it can redraw itself. */
  changed(device, path) {
    this.controls.get(device)?.changed(path);
    this.refreshSoon();
  }

  /** Looks up a bound parameter: {controls, def, device, path} or null. */
  param(target) {
    const parts = splitTarget(target);
    if (!parts) return null;
    const tree = this.app.client.trees.get(parts[0]);
    const def = tree?.param(parts[1]);
    return def ? { controls: this.controlsFor(parts[0]), def, device: parts[0], tree } : null;
  }

  /** The element every node sits in, with its resolved colours, outline, text and size. */
  box(n, tag, ...classes) {
    const e = el(tag, { class: ["dn", `dn-${n.kind}`, ...classes].join(" "), "data-node": n.id });
    const s = e.style;
    if (n.background) s.backgroundColor = n.background;
    if (n.outline?.width > 0 && n.outline.color) {
      s.border = `${n.outline.width}px solid ${n.outline.color}`;
    }
    if (n.outline?.radius != null) s.borderRadius = `${rem(n.outline.radius)}rem`;
    if (n.text) {
      s.color = n.text.color;
      s.fontSize = `${rem(n.text.size)}rem`;
      s.fontWeight = String(weightOf(n.text.weight));
    }
    const { min, grow } = sizeOf(n.size);
    if (min) s.minWidth = `${min}rem`;
    if (grow) {
      s.flex = "1 1 0";
      s.minWidth = "0";
    }
    if (n.min_touch) s.setProperty("--touch", `${rem(n.min_touch)}rem`);
    return e;
  }

  render(n, depth) {
    const draw = this[`draw_${n.kind}`] ?? this.draw_unknown;
    return draw.call(this, n, depth);
  }

  kids(n, depth) {
    return n.children.map((c) => this.render(c, depth)).filter(Boolean);
  }

  // Containers.

  draw_stack(n, depth) {
    const e = this.box(n, "div", n.props.direction === "row" ? "row-dir" : "col-dir");
    e.append(...this.kids(n, depth));
    return e;
  }

  draw_flow(n, depth) {
    const e = this.box(n, "div", "row-dir");
    e.append(...this.kids(n, depth));
    return e;
  }

  // Free positions are drawn as a flow here: the browser lays out by reading order.
  draw_canvas(n, depth) {
    return this.draw_flow(n, depth);
  }

  draw_group(n, depth) {
    const e = this.box(n, "section", n.props.direction === "column" ? "col-dir" : "row-dir");
    if (n.label) {
      const h = el(`h${heading(depth)}`, { id: `h-${n.id}`.replace(/[^\w-]/g, "_"), class: "dash-heading" }, n.label);
      e.setAttribute("aria-labelledby", h.id);
      e.append(h);
    }
    e.append(...this.kids(n, depth + 1));
    return e;
  }

  draw_grid(n, depth) {
    const e = this.box(n, "div", "grid");
    const cols = Math.max(1, Number(n.props.columns) || 1);
    // As many columns as fit, never narrower than 12 rem, so content fits and a phone shows fewer faders, so a phone shows fewer faders.
    e.style.gridTemplateColumns = `repeat(auto-fill, minmax(max(12rem, calc((100% - ${cols - 1} * 0.75rem) / ${cols})), 1fr))`;
    const paged = n.children.find((c) => c.paging);
    if (paged) {
      const bar = this.banks(n, paged);
      bar.style.gridColumn = "1 / -1";
      e.append(bar);
    }
    e.append(...this.kids(n, depth));
    return e;
  }

  /** Previous and next bank, saying which channels are shown. */
  banks(grid, sample) {
    const [page, total] = sample.paging;
    const id = baseId(sample.id);
    const text = el("span", { class: "banks-text" }, bankText(grid.children, sample.paging));
    const turn = (by) => {
      const next = page - 1 + by;
      if (next < 0 || next >= total) {
        this.app.announcer.say(by > 0 ? "Last bank." : "First bank.");
        return;
      }
      this.state.pages[id] = next;
      this.bankPending = true;
      this.refresh();
    };
    const button = (label, by, off) =>
      el("button", { type: "button", disabled: off, "data-key": `bank ${id} ${label}`, onclick: () => turn(by) }, label);
    return el(
      "div",
      { class: "banks", role: "group", "aria-label": `Banks, ${page} of ${total}` },
      button("Previous bank", -1, page <= 1),
      text,
      button("Next bank", 1, page >= total),
    );
  }

  draw_scroll(n, depth) {
    const axis = n.props.axis ?? "vertical";
    const e = this.box(n, "div", "scroll", `scroll-${axis}`);
    // A scrolling area must be reachable by keyboard, and named.
    e.setAttribute("role", "region");
    e.setAttribute("tabindex", "0");
    e.setAttribute("aria-label", n.label || "Scrolling area");
    if (axis !== "horizontal") e.style.maxHeight = `${rem(Number(n.props.height) || 360)}rem`;
    e.append(...this.kids(n, depth));
    return e;
  }

  draw_layer(n, depth) {
    const e = this.box(n, "div", "layer");
    for (const c of this.kids(n, depth)) {
      c.style.gridArea = "1 / 1";
      e.append(c);
    }
    return e;
  }

  /** One page at a time, with buttons that say where you are. */
  draw_pager(n, depth) {
    const e = this.box(n, "div", "pager");
    const pages = this.kids(n, n.label ? depth + 1 : depth);
    if (n.label) e.append(el(`h${heading(depth)}`, { class: "dash-heading" }, n.label));
    if (!pages.length) return e;
    const memory = this.state.pages;
    const key = `pager:${n.id}`;
    const name = (i) => n.children[i].label || `${i + 1}`;
    const show = el("div", { class: "pager-page" });
    const text = el("span", { class: "banks-text" });
    const prev = el("button", { type: "button", "data-key": `${key} previous`, onclick: () => turn(-1) }, "Previous page");
    const next = el("button", { type: "button", "data-key": `${key} next`, onclick: () => turn(1) }, "Next page");
    const draw = () => {
      const i = Math.min(memory[key] ?? 0, pages.length - 1);
      show.replaceChildren(pages[i]);
      text.textContent = `Page ${i + 1} of ${pages.length}, ${name(i)}`;
      prev.disabled = i === 0;
      next.disabled = i === pages.length - 1;
    };
    const turn = (by) => {
      memory[key] = Math.min(Math.max((memory[key] ?? 0) + by, 0), pages.length - 1);
      draw();
      this.app.announcer.say(text.textContent);
    };
    draw();
    if (pages.length > 1) e.append(el("div", { class: "banks", role: "group", "aria-label": "Pages" }, prev, text, next));
    e.append(show);
    return e;
  }

  /** A tab for each child; the chosen one is shown. Arrow keys move between tabs. */
  draw_tabs(n, depth) {
    const e = this.box(n, "div", "tabs");
    const pages = this.kids(n, n.label ? depth + 1 : depth);
    if (n.label) e.append(el(`h${heading(depth)}`, { class: "dash-heading" }, n.label));
    const memory = this.state.pages;
    const key = `tabs:${n.id}`;
    const panel = el("div", { role: "tabpanel", class: "tabs-panel" });
    const name = (i) => n.children[i].label || `${i + 1}`;
    const list = el("div", { role: "tablist", class: "row", "aria-label": n.label || "Tabs" });
    const tabs = pages.map((_, i) =>
      el(
        "button",
        {
          type: "button",
          role: "tab",
          id: `tab-${key}-${i}`.replace(/[^\w-]/g, "_"),
          "data-key": `${key} ${i}`,
          onclick: () => choose(i, true),
          onkeydown: (ev) => {
            const by = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[ev.key];
            if (!by) return;
            ev.preventDefault();
            choose((i + by + pages.length) % pages.length, true, true);
          },
        },
        name(i),
      ),
    );
    const choose = (i, say, focus) => {
      memory[key] = i;
      tabs.forEach((t, j) => {
        t.setAttribute("aria-selected", String(i === j));
        t.tabIndex = i === j ? 0 : -1;
        t.setAttribute("aria-label", `${name(j)}, tab ${j + 1} of ${pages.length}${i === j ? ", chosen" : ""}`);
      });
      panel.setAttribute("aria-labelledby", tabs[i].id);
      panel.replaceChildren(pages[i]);
      if (focus) tabs[i].focus();
      if (say) this.app.announcer.say(`${name(i)} tab, chosen.`);
    };
    list.append(...tabs);
    if (pages.length) {
      choose(Math.min(memory[key] ?? 0, pages.length - 1));
      e.append(list, panel);
    }
    return e;
  }

  // Leaves. Every one that a person uses has a spoken name and says its state in words.

  /** A control that cannot work because its parameter is not on this device. */
  missing(n) {
    const e = this.box(n, "p", "unavailable");
    e.textContent = `${n.label ?? "Control"}: not available on this device.`;
    return e;
  }

  /** A bound parameter with the node's own range and steps laid over it. */
  limited(n, def) {
    const range = def.range ? { ...def.range, min: n.min ?? def.range.min, max: n.max ?? def.range.max } : def.range;
    const steps = { ...(def.steps ?? {}), ...(n.fine != null ? { fine: n.fine } : {}), ...(n.coarse != null ? { coarse: n.coarse } : {}) };
    return { ...def, range, steps };
  }

  /** A fader or knob: a real slider with step buttons and typed entry. */
  slider(n) {
    const p = this.param(n.targets[0]);
    if (!p) return this.missing(n);
    const label = n.label || p.def.name;
    const e = this.box(n, "div", "field");
    if (p.def.range && ["level", "number"].includes(p.def.kind)) {
      const def = this.limited(n, p.def);
      e.append(el("span", { class: "dash-label", "aria-hidden": "true" }, label), p.controls.slider(def, { label }));
    } else {
      e.append(p.controls.control(p.def));
    }
    return e;
  }

  draw_fader(n) {
    return this.slider(n);
  }

  draw_knob(n) {
    return this.slider(n);
  }

  draw_toggle(n) {
    const p = this.param(n.targets[0]);
    if (!p) return this.missing(n);
    const e = this.box(n, "div", "switch-box");
    e.append(p.def.kind === "toggle" ? p.controls.pressed(p.def, n.label || p.def.name, "", "on") : p.controls.control(p.def));
    return e;
  }

  draw_button(n) {
    const e = this.box(n, "div", "switch-box");
    const p = this.param(n.targets[0]);
    const label = n.label || p?.def.name || "Button";
    if (p?.def.kind === "toggle") {
      e.append(p.controls.pressed(p.def, label, "", "on"));
    } else if (p?.def.kind === "trigger") {
      e.append(el("button", { type: "button", "data-key": `dash ${n.id}`, onclick: () => p.controls.trigger(p.def) }, label));
    } else if (n.sets) {
      const value = n.props.value ?? n.targets[0];
      e.append(el("button", { type: "button", "data-key": `dash ${n.id}`, onclick: () => this.setVar(n.sets, value) }, label));
    } else {
      return this.missing(n);
    }
    return e;
  }

  /** Choices as buttons: one of a parameter's options, or a value for a variable. */
  draw_selector(n) {
    const e = this.box(n, "div", "choices");
    const label = n.label || "Choice";
    const p = this.param(n.targets[0]);
    let items = [];
    let current = () => undefined;
    let choose = () => {};
    let watch = (draw) => draw();
    if (p && (p.def.kind === "enum" || p.def.kind === "color")) {
      items = p.def.options.map((o) => ({ id: o.key, label: o.label }));
      current = () => p.controls.value(p.def.path);
      choose = (id) => p.controls.set(p.def, id);
      watch = (draw) => p.controls.watch([p.def.path], draw);
    } else if (n.sets) {
      const opts = n.props.options;
      if (Array.isArray(opts)) items = opts.map((o) => ({ id: String(o.value), label: o.label ?? String(o.value) }));
      else if (n.min != null && n.max != null && n.max >= n.min && n.max - n.min <= 200) {
        const noun = n.props.noun ? `${n.props.noun[0].toUpperCase()}${n.props.noun.slice(1)} ` : "";
        for (let i = n.min; i <= n.max; i++) items.push({ id: String(i), label: `${noun}${i}` });
      }
      current = () => {
        const v = this.value(n.sets);
        return v === undefined ? undefined : String(v);
      };
      choose = (id) => {
        this.setVar(n.sets, id);
        this.app.announcer.say(`${items.find((i) => i.id === id)?.label ?? id}, chosen.`);
      };
      watch = (draw) => this.watchVar(n.sets, draw);
    } else {
      return this.missing(n);
    }
    const group = el("div", { role: "group", "aria-label": label, class: "row" });
    const buttons = items.map((it) =>
      el("button", { type: "button", "data-key": `dash ${n.id} ${it.id}`, onclick: () => choose(it.id) }, it.label),
    );
    watch(() => {
      buttons.forEach((b, i) => {
        const on = String(current()) === items[i].id;
        b.setAttribute("aria-pressed", String(on));
      });
    });
    e.append(el("span", { class: "dash-label", "aria-hidden": "true" }, label), group);
    group.append(...buttons);
    return e;
  }

  /** A readout: the name, then the value in words. Large modules say the state, not a colour. */
  readout(n, ...classes) {
    const e = this.box(n, "div", "readout", ...classes);
    e.setAttribute("role", "group");
    const name = el("span", { class: "dash-label", id: `l-${n.id}`.replace(/[^\w-]/g, "_") }, n.label ?? "");
    e.setAttribute("aria-labelledby", name.id);
    const value = el("span", { class: "dash-value" });
    const target = n.targets[0];
    const p = this.param(target);
    if (p) {
      p.controls.watch([p.def.path], () => (value.textContent = p.controls.text(p.def)));
    } else {
      // A plain value such as the selected channel's number, or a parameter this device lacks.
      value.textContent = target && !splitTarget(target) ? target : "not available yet";
    }
    e.append(name, value);
    return e;
  }

  draw_display(n) {
    return this.readout(n);
  }

  draw_indicator(n) {
    return this.readout(n, "indicator");
  }

  draw_label(n) {
    const e = this.box(n, "p", "dash-text");
    e.textContent = n.label ?? n.targets[0] ?? "";
    return e;
  }

  draw_image(n) {
    // Pictures are not loaded from other places; the name stands in for them.
    return this.draw_label(n);
  }

  /** A meter is read on demand, as on the other pages: a button that speaks the peak. */
  draw_meter(n) {
    const e = this.box(n, "div", "switch-box");
    const id = meterIdOf(n.targets[0]);
    if (!id || !splitTarget(id)) return this.missing(n);
    const label = n.label || "Meter";
    e.append(
      el(
        "button",
        {
          type: "button",
          "data-key": `dash ${n.id}`,
          onclick: async () => {
            try {
              this.app.announcer.say(speakMeter(label, await this.app.client.meterPeak(id)));
            } catch (x) {
              this.app.announcer.say(`${label}: ${x.message}`);
            }
          },
        },
        `${label}, speak peak level`,
      ),
    );
    return e;
  }

  /**
   * Graphs and pads are drawn as their settings: the switch first, then every parameter as a
   * control with exact entry. Each is a list, so nothing needs dragging.
   */
  settings(n, depth) {
    const e = this.box(n, "div", "settings");
    const label = n.label || "Settings";
    const params = n.targets.map((t) => this.param(t)).filter(Boolean);
    if (!params.length) return this.missing(n);
    const first = params[0];
    if (first.def.kind === "toggle") e.append(first.controls.pressed(first.def, label, "", "on"));
    else e.append(el(`h${heading(depth)}`, { class: "dash-heading" }, label));
    const rest = first.def.kind === "toggle" ? params.slice(1) : params;
    if (rest.length) {
      e.append(
        el(
          "details",
          {},
          el("summary", { "data-key": `dash ${n.id} settings` }, `${label} settings, ${rest.length} controls`),
          el("div", { class: "controls" }, ...rest.map((p) => p.controls.control(p.def))),
        ),
      );
    }
    return e;
  }

  /** Drawn as a graph when it is bound to a strip's EQ, compressor or gate; otherwise as its settings. */
  graph(n, depth) {
    const place = graphPlace(n.targets[0]);
    return (place && drawGraph(this, n, place, heading(depth))) || this.settings(n, depth);
  }

  draw_eq_graph(n, depth) {
    return this.graph(n, depth);
  }

  draw_dynamics_curve(n, depth) {
    return this.graph(n, depth);
  }

  draw_xy_pad(n, depth) {
    return this.settings(n, depth);
  }

  /** Scenes as buttons. Recall asks first, as everywhere else. */
  draw_scene_list(n, depth) {
    const device = splitTarget(n.targets[0])?.[0];
    const tree = device && this.app.client.trees.get(device);
    if (!tree) return this.missing(n);
    const scenes = tree.params.filter((p) => p.kind === "trigger" && p.group.split("/")[0] === "scene");
    const e = this.box(n, "div", "scenes");
    const h = el(`h${heading(depth)}`, { class: "dash-heading", id: `h-${n.id}`.replace(/[^\w-]/g, "_") }, n.label || "Scenes");
    e.append(h);
    if (!scenes.length) e.append(el("p", {}, "No named scenes on this device."));
    else {
      const c = this.controlsFor(device);
      // A long list scrolls in its own area, which the keyboard can reach.
      const list = el("ul", { class: "links" }, ...scenes.map((d) => el("li", {}, c.control(d))));
      e.append(el("div", { class: "scenes-list", role: "region", tabindex: "0", "aria-labelledby": h.id }, list));
    }
    return e;
  }

  /** A channel strip: pick it for the panel, then the same strip as the other pages. */
  draw_strip(n) {
    const item = itemPath(n.id);
    const target = splitTarget(n.targets[0]);
    if (!target || !item) return this.missing(n);
    const [device, path] = target;
    const tree = this.app.client.trees.get(device);
    if (!tree) return this.missing(n);
    const controls = this.controlsFor(device);
    let strip = stripFor(tree, item);
    if (!strip || path !== `${item}/fader`) {
      // A send or another level on this item: its own level, and its on switch if it has one.
      const name = tree.group(item)?.name ?? n.label ?? item;
      const on = path.replace(/\/level$/, "/on");
      strip = {
        id: item,
        name,
        number: numberLabel(item),
        fader: path,
        sendOn: on !== path && tree.param(on) ? on : undefined,
      };
    }
    const e = this.box(n, "div", "dstrip");
    if (n.sets) {
      const number = itemNumber(n.id);
      const pick = el(
        "button",
        { type: "button", class: "select", "data-key": `dash select ${n.id}`, onclick: () => this.setVar(n.sets, number) },
        `Select ${strip.number}`,
      );
      this.watchVar(n.sets, () => pick.setAttribute("aria-pressed", String(Number(this.value(n.sets)) === number)));
      e.append(pick);
    }
    e.append(el("ul", { class: "strips one" }, controls.strip(strip, false)));
    return e;
  }

  draw_spacer(n) {
    const e = this.box(n, "div");
    e.setAttribute("aria-hidden", "true");
    return e;
  }

  draw_divider(n) {
    const e = this.box(n, "div", "divider");
    e.setAttribute("aria-hidden", "true");
    return e;
  }

  draw_unknown(n, depth) {
    const e = this.box(n, "div");
    if (n.label) e.append(el("p", {}, n.label));
    e.append(...this.kids(n, depth));
    return e;
  }
}
