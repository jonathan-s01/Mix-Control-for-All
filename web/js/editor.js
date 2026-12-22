// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// The dashboard editor (spec/dashboards.md 12). Everything is a list and every change is one
// operation with a spoken result, so it works fully with a screen reader and a keyboard.
// The file lives on the server, which applies the operations, checks the result and saves it.

import { confirmDialog, el } from "./controls.js";

const SIZES = ["", "small", "medium", "large", "huge", "fill"];
let uid = 0;
const nextId = (p) => `${p}-${++uid}`;

/** A labelled text field: returns {box, input}. */
function field(label, value = "", { multi = false, hint = "", key = "" } = {}) {
  const id = nextId("f");
  const input = el(multi ? "textarea" : "input", { id, rows: multi ? 4 : false, autocomplete: "off", "aria-describedby": hint && `${id}-h`, "data-key": key || false });
  input.value = value ?? "";
  return { input, box: el("div", { class: "field" }, el("label", { for: id }, label), input, hint && el("p", { id: `${id}-h`, class: "hint" }, hint)) };
}

/** A rule's selector as a phrase, in the words the form uses. */
export function describeSelector(m) {
  if (m === "all") return "Every item inside";
  const [k, v] = Object.entries(m ?? {})[0] ?? [];
  const odd = v?.odd ? "second of each pair" : "first of each pair";
  return (
    {
      kind: `Items of kind ${v}`,
      tag: `Items tagged ${v}`,
      id: `The item ${v}`,
      row: `Row ${v}`,
      column: `Column ${v}`,
      alternating_rows: `Every other row, starting with the ${odd}`,
      alternating_columns: `Every other column, starting with the ${odd}`,
      checkerboard: `Chessboard pattern, ${odd}`,
    }[k] ?? "Unknown choice"
  );
}

/** What a style rule sets, as a phrase. */
export function describeStyle(st = {}) {
  const parts = [];
  if (st.background) parts.push(`background ${st.background}`);
  if (st.text?.color) parts.push(`text colour ${st.text.color}`);
  if (st.text?.size) parts.push(`text size ${st.text.size}`);
  if (st.outline?.color) parts.push(`outline colour ${st.outline.color}`);
  if (st.outline?.width) parts.push(`outline width ${st.outline.width}`);
  return parts.join(", ") || "no changes";
}

const num = (text) => (text.trim() === "" ? undefined : Number(text));

export class EditorPage {
  constructor(app, { file, host, title }) {
    this.app = app;
    this.file = file;
    this.host = host;
    this.setTitle = title;
    this.sel = null;
    this.node = null;
    this.state = null;
    this.stopped = false;
  }

  say(text, urgent = false) {
    if (text) this.app.announcer.say(text, { urgent });
  }

  async start() {
    this.host.replaceChildren(el("p", { role: "status" }, "Opening the dashboard for editing."));
    const r = await this.app.client.dashEdit({ open: { file: this.file } });
    if (r.error) {
      this.host.replaceChildren(el("p", { role: "alert", class: "error" }, r.error));
      return;
    }
    this.state = r.state;
    this.setTitle(`Edit ${r.state.name}`);
    this.draw();
  }

  stop() {
    this.stopped = true;
    this.app.client.dashEdit({ close: true }).catch(() => {});
  }

  /** Sends an action, speaks the answer, and redraws. Resolves to the reply, or null on an error. */
  async act(action, { quiet = false } = {}) {
    let r;
    try {
      r = await this.app.client.dashEdit(action);
    } catch (e) {
      this.say(e.message, true);
      return null;
    }
    if (r.state) {
      this.state = r.state;
      this.setTitle(`Edit ${r.state.name}`);
    }
    if (r.error) {
      this.say(r.error, true);
      this.problem = r.error;
      this.draw();
      return null;
    }
    this.problem = "";
    if (!quiet) this.say(r.said);
    this.lastSaid = r.said ?? "";
    if (this.sel?.kind === "node") {
      const n = await this.app.client.dashEdit({ node: { id: this.sel.id } });
      this.node = n.node ?? null;
      if (!this.node) this.sel = null;
    }
    this.draw();
    return r;
  }

  op(op, opts) {
    return this.act({ op }, opts);
  }

  draw() {
    if (this.stopped) return;
    const key = document.activeElement?.dataset?.key;
    const s = this.state;
    this.host.replaceChildren(
      this.toolbar(s),
      this.checker(s),
      el("h2", { id: "outline-h", tabindex: "-1" }, "Outline"),
      this.outline(s),
      this.details(s),
      this.dashboardSettings(s),
    );
    if (key) [...this.host.querySelectorAll("[data-key]")].find((e) => e.dataset.key === key)?.focus();
    if (this.focusDetails) {
      this.focusDetails = false;
      this.host.querySelector("#details-h")?.focus();
    }
  }

  toolbar(s) {
    return el(
      "div",
      { class: "row" },
      el("button", { type: "button", "data-key": "undo", disabled: !s.can_undo, onclick: () => this.act({ undo: true }) }, "Undo"),
      el("button", { type: "button", "data-key": "redo", disabled: !s.can_redo, onclick: () => this.act({ redo: true }) }, "Redo"),
      el("a", { href: `#/dash/file~${encodeURIComponent(s.file)}`, class: "linkbutton" }, "Open this dashboard"),
      el("a", { href: "#/dashboards", class: "linkbutton" }, "All dashboards"),
      el("p", { role: "status", class: "state" }, this.problem || this.lastSaid || `Editing ${s.file}. Changes are saved as you make them.`),
    );
  }

  checker(s) {
    if (!s.issues.length) return el("p", {}, "The checker found nothing to fix.");
    return el(
      "details",
      { open: s.has_errors },
      el("summary", { "data-key": "checker" }, `Checker notes, ${s.issues.length}${s.has_errors ? ", some must be fixed before saving" : ""}`),
      el("ul", {}, ...s.issues.map((t) => el("li", {}, t))),
    );
  }

  /** Screens, views and items as nested lists, in reading order. */
  outline(s) {
    const root = el("ul", { class: "outline", "aria-labelledby": "outline-h" });
    const stack = [{ depth: -1, ul: root }];
    for (const r of s.rows) {
      while (stack[stack.length - 1].depth >= r.depth) stack.pop();
      const parent = stack[stack.length - 1];
      const here = this.sel && this.sel.kind === r.row && this.sel.screen === r.screen && (this.sel.view ?? "") === r.view && (this.sel.id ?? "") === r.id;
      const b = el(
        "button",
        {
          type: "button",
          class: "outline-row",
          "aria-current": here ? "true" : false,
          "data-key": `row ${r.row} ${r.screen} ${r.view} ${r.id}`,
          onclick: () => this.select(r),
        },
        r.spoken,
      );
      const li = el("li", {}, b);
      parent.ul.append(li);
      const entry = { depth: r.depth, li, ul: null };
      Object.defineProperty(entry, "ul", {
        get() {
          if (!this._ul) {
            this._ul = el("ul", {});
            li.append(this._ul);
          }
          return this._ul;
        },
      });
      stack.push(entry);
    }
    return root;
  }

  async select(r) {
    this.sel = { kind: r.row, screen: r.screen, view: r.view, id: r.id, container: r.container, spoken: r.spoken, nodeKind: r.kind };
    this.node = null;
    if (r.row === "node") {
      const n = await this.app.client.dashEdit({ node: { id: r.id } });
      this.node = n.node ?? null;
    }
    this.focusDetails = true;
    this.say(`Selected. ${r.spoken}.`);
    this.draw();
  }

  /** Buttons that run one operation, with a confirm for the dangerous ones. */
  button(text, key, fn, extra = {}) {
    return el("button", { type: "button", "data-key": key, onclick: fn, ...extra }, text);
  }

  details(s) {
    const sec = el("section", { "aria-labelledby": "details-h" });
    const sel = this.sel;
    sec.append(el("h2", { id: "details-h", tabindex: "-1" }, sel ? "Selected item" : "Nothing selected"));
    if (!sel) {
      sec.append(el("p", {}, "Choose a row in the outline to change it."));
      return sec;
    }
    sec.append(el("p", {}, sel.spoken));
    if (sel.kind === "screen") return this.screenDetails(sec, s, sel);
    if (sel.kind === "view") return this.viewDetails(sec, sel);
    if (!this.node) return sec;
    return this.nodeDetails(sec, s, sel, this.node);
  }

  screenDetails(sec, s, sel) {
    const name = field("Screen name", s.rows.find((r) => r.row === "screen" && r.screen === sel.screen)?.spoken.replace(/^Screen /, "").replace(/, \d+ views?$/, ""), { key: "screen-name" });
    const view = field("New view title", "", { key: "new-view" });
    sec.append(
      name.box,
      this.button("Rename screen", "rename-screen", () => this.op({ op: "rename", screen: sel.screen, view: null, name: name.input.value })),
      view.box,
      this.button("Add view", "add-view", async () => {
        const made = await this.act({ make: { what: "view", title: view.input.value || "New view" } }, { quiet: true });
        if (made?.made) this.op({ op: "add_view", screen: sel.screen, view: made.made });
      }),
      this.button("Remove this screen", "remove-screen", async () => {
        if (await confirmDialog(`Remove the screen and everything on it?`)) {
          this.sel = null;
          this.op({ op: "remove_screen", id: sel.screen });
        }
      }),
    );
    return sec;
  }

  viewDetails(sec, sel) {
    const title = sel.spoken.replace(/^View /, "");
    const name = field("View title", title, { key: "view-name" });
    sec.append(
      name.box,
      this.button("Rename view", "rename-view", () => this.op({ op: "rename", screen: sel.screen, view: sel.view, name: name.input.value })),
      el("p", {}, "To add items, choose the view's first item in the outline, which holds the rest."),
      this.button("Remove this view", "remove-view", async () => {
        if (await confirmDialog("Remove the view and everything on it?")) {
          this.sel = null;
          this.op({ op: "remove_view", screen: sel.screen, view: sel.view });
        }
      }),
    );
    return sec;
  }

  nodeDetails(sec, s, sel, n) {
    const id = n.id;
    const form = (title, ...kids) => el("fieldset", {}, el("legend", {}, title), ...kids);

    // Name and place.
    const label = field("Label", n.label ?? "", { hint: "Spoken by screen readers. Required for anything a person uses.", key: "label" });
    sec.append(
      form("Name", label.box, this.button("Set label", "set-label", () => this.op({ op: "set_label", id, label: label.input.value.trim() || null }))),
    );

    // Size.
    const sizeNow = n.size == null ? "" : String(n.size);
    const named = el("select", { id: nextId("f"), "data-key": "size" }, ...SIZES.map((v) => el("option", { value: v }, v || "Default")));
    const points = field("Or exact points", typeof n.size === "number" ? String(n.size) : "", { key: "size-points" });
    named.value = SIZES.includes(sizeNow) ? sizeNow : "";
    sec.append(
      form(
        "Size",
        el("label", { for: named.id }, "Size"),
        named,
        points.box,
        this.button("Set size", "set-size", () => {
          const p = num(points.input.value);
          const size = p !== undefined && Number.isFinite(p) ? p : named.value || null;
          this.op({ op: "set_size", id, size });
        }),
      ),
    );

    // Binding.
    const b = n.bind ?? {};
    const targets = field("Targets, one per line", (b.targets ?? []).join("\n"), { multi: true, hint: "For example x32-main:ch/01/mix/fader. Use {sel.channel:02} for a variable.", key: "targets" });
    const sets = field("Variable to set when used", b.sets ?? "", { key: "sets" });
    const lo = field("Lowest value", b.min ?? "", { key: "min" });
    const hi = field("Highest value", b.max ?? "", { key: "max" });
    sec.append(
      form(
        "Binding",
        targets.box,
        sets.box,
        lo.box,
        hi.box,
        this.button("Set binding", "set-bind", () => {
          const list = targets.input.value.split("\n").map((t) => t.trim()).filter(Boolean);
          const bind = list.length || sets.input.value.trim() ? { targets: list, sets: sets.input.value.trim() || undefined, min: num(lo.input.value), max: num(hi.input.value), fine: b.fine, coarse: b.coarse } : null;
          this.op({ op: "set_bind", id, bind });
        }),
      ),
    );

    // Visibility.
    const vis = field("Show only while this is true", n.visible ?? "", { hint: "An expression such as mode == 'show'. Empty means always shown.", key: "visible" });
    sec.append(form("Visibility", vis.box, this.button("Set condition", "set-visible", () => this.op({ op: "set_visible", id, expr: vis.input.value.trim() || null }))));

    // Style.
    sec.append(this.styleForm(s, n, form));

    // Style rules for what is inside, for containers only.
    if (s.rows.find((r) => r.row === "node" && r.id === n.id)?.container) sec.append(this.styleRulesForm(s, n, form));

    // Properties.
    sec.append(this.propsForm(n, form));

    // Rules.
    sec.append(this.rulesForm(n, form));

    // Structure.
    sec.append(this.structureForm(s, sel, n, form));
    return sec;
  }

  styleForm(s, n, form) {
    const st = n.style ?? {};
    const bg = field("Background colour", st.background ?? "", { hint: "A theme colour such as accent or surface.alt, or #RRGGBB.", key: "style-bg" });
    const fg = field("Text colour", st.text?.color ?? "", { key: "style-fg" });
    const size = field("Text size in points", st.text?.size ?? "", { key: "style-size" });
    const oc = field("Outline colour", st.outline?.color ?? "", { key: "style-oc" });
    const ow = field("Outline width", st.outline?.width ?? "", { key: "style-ow" });
    return form(
      "Style",
      bg.box,
      fg.box,
      size.box,
      oc.box,
      ow.box,
      el(
        "div",
        { class: "row" },
        this.button("Apply style", "set-style", () => {
          const patch = {};
          if (bg.input.value.trim()) patch.background = bg.input.value.trim();
          const text = {};
          if (fg.input.value.trim()) text.color = fg.input.value.trim();
          if (num(size.input.value) !== undefined) text.size = num(size.input.value);
          if (Object.keys(text).length) patch.text = text;
          const outline = {};
          if (oc.input.value.trim()) outline.color = oc.input.value.trim();
          if (num(ow.input.value) !== undefined) outline.width = num(ow.input.value);
          if (Object.keys(outline).length) patch.outline = outline;
          this.op({ op: "set_style", id: n.id, patch });
        }),
        this.button("Check contrast of text on background", "contrast", async () => {
          const r = await this.act({ contrast: { fg: fg.input.value.trim() || "text", bg: bg.input.value.trim() || "surface", theme: s.theme || "system-dark" } }, { quiet: true });
          this.say(r?.said);
        }),
        this.button("Clear own style", "clear-style", () => this.op({ op: "clear_style", id: n.id })),
      ),
    );
  }

  /** Style rules that reach the items inside a container: by kind, tag, ID, row, column or pattern. */
  styleRulesForm(s, n, form) {
    const rules = n.styles ?? [];
    const KINDS = [
      ["all", "Every item inside", false],
      ["kind", "Items of one kind, such as fader", true],
      ["tag", "Items with one tag, such as mute", true],
      ["id", "The item with one ID", true],
      ["row", "One row of a grid, counting from 1", true],
      ["column", "One column of a grid, counting from 1", true],
      ["alternating_rows", "Every other row", false],
      ["alternating_columns", "Every other column", false],
      ["checkerboard", "Like a chessboard", false],
    ];
    const pick = el("select", { id: nextId("f"), "data-key": "rule-kind" }, ...KINDS.map(([v, t]) => el("option", { value: v }, t)));
    const value = field("Which one", "", { hint: "The kind, tag, ID, row number or column number the choice above needs.", key: "rule-value" });
    const odd = el("input", { type: "checkbox", id: nextId("f"), "data-key": "rule-odd" });
    const bg = field("Background colour", "", { key: "rule-bg" });
    const fg = field("Text colour", "", { key: "rule-fg" });
    const size = field("Text size in points", "", { key: "rule-size" });
    const oc = field("Outline colour", "", { key: "rule-oc" });
    const ow = field("Outline width", "", { key: "rule-ow" });
    return form(
      "Style rules for the items inside",
      rules.length
        ? el(
            "ol",
            { "data-key": "rule-list" },
            ...rules.map((r, i) =>
              el(
                "li",
                {},
                `${describeSelector(r.match)}: ${describeStyle(r.style)}. `,
                this.button(`Remove style rule ${i + 1}`, `rule-remove ${i + 1}`, () => this.op({ op: "remove_style_rule", id: n.id, number: i + 1 })),
              ),
            ),
          )
        : el("p", {}, "No style rules. Later rules win over earlier ones, and a rule with the same choice as the newest one updates it."),
      el("label", { for: pick.id }, "Which items"),
      pick,
      value.box,
      el("div", { class: "field" }, odd, el("label", { for: odd.id }, "The second of each pair instead of the first (every other row, column or chessboard)")),
      bg.box,
      fg.box,
      size.box,
      oc.box,
      ow.box,
      this.button("Add or update style rule", "add-style-rule", () => {
        const kind = pick.value;
        const text = value.input.value.trim();
        let selector;
        if (kind === "all") selector = "all";
        else if (["kind", "tag", "id"].includes(kind)) {
          if (!text) return this.say("Say which one: the kind, tag or ID to match.", true);
          selector = { [kind]: text };
        } else if (kind === "row" || kind === "column") {
          const k = Number(text);
          if (!Number.isInteger(k) || k < 1) return this.say("A row or column is a whole number from 1.", true);
          selector = { [kind]: k };
        } else selector = { [kind]: { odd: odd.checked } };
        const patch = {};
        if (bg.input.value.trim()) patch.background = bg.input.value.trim();
        const t = {};
        if (fg.input.value.trim()) t.color = fg.input.value.trim();
        if (num(size.input.value) !== undefined) t.size = num(size.input.value);
        if (Object.keys(t).length) patch.text = t;
        const o = {};
        if (oc.input.value.trim()) o.color = oc.input.value.trim();
        if (num(ow.input.value) !== undefined) o.width = num(ow.input.value);
        if (Object.keys(o).length) patch.outline = o;
        if (!Object.keys(patch).length) return this.say("Give at least one colour, size or outline for the rule to apply.", true);
        this.op({ op: "style_rule", id: n.id, selector, patch });
      }),
    );
  }

  propsForm(n, form) {
    const entries = Object.entries(n.props ?? {});
    const key = field("Setting name", "", { hint: "For example direction, columns, axis, noun.", key: "prop-key" });
    const val = field("Value, as JSON", "", { hint: 'For example "row", 8, true. Empty removes it.', key: "prop-val" });
    return form(
      "Settings of this item",
      entries.length
        ? el(
            "ul",
            {},
            ...entries.map(([k, v]) =>
              el(
                "li",
                {},
                `${k}: ${JSON.stringify(v)} `,
                this.button(`Edit ${k}`, `prop-edit ${k}`, () => {
                  key.input.value = k;
                  val.input.value = JSON.stringify(v);
                  val.input.focus();
                }),
                this.button(`Remove ${k}`, `prop-remove ${k}`, () => this.op({ op: "set_prop", id: n.id, key: k, value: null })),
              ),
            ),
          )
        : el("p", {}, "No settings."),
      key.box,
      val.box,
      this.button("Set", "set-prop", () => {
        const k = key.input.value.trim();
        if (!k) return this.say("Enter a setting name.", true);
        let value = null;
        if (val.input.value.trim()) {
          try {
            value = JSON.parse(val.input.value);
          } catch {
            return this.say("The value must be JSON, for example \"row\", 8 or true.", true);
          }
        }
        this.op({ op: "set_prop", id: n.id, key: k, value });
      }),
    );
  }

  rulesForm(n, form) {
    const rules = n.rules ?? [];
    const when = field("When", "", { hint: "An expression such as x32-main:main/st/mix/fader > -3.", key: "rule-when" });
    const hold = field("Hold for milliseconds", "", { key: "rule-for" });
    const then = field("Then, as JSON", '[{"announce": "Main is loud"}]', { multi: true, hint: 'Actions such as {"announce": "text"}, {"set": {"mode": "show"}}, {"style": {...}}, {"go_to_view": "id"}.', key: "rule-then" });
    return form(
      "Rules",
      rules.length
        ? el(
            "ol",
            {},
            ...rules.map((r, i) =>
              el(
                "li",
                {},
                `When ${r.when}${r.for_ms ? ` for ${r.for_ms} ms` : ""}: ${JSON.stringify(r.then)} `,
                this.button(`Remove rule ${i + 1}`, `rule-remove ${i}`, () => this.op({ op: "remove_rule", id: n.id, number: i + 1 })),
              ),
            ),
          )
        : el("p", {}, "No rules."),
      when.box,
      hold.box,
      then.box,
      this.button("Add rule", "add-rule", () => {
        let list;
        try {
          list = JSON.parse(then.input.value);
        } catch {
          return this.say("The actions must be a JSON list.", true);
        }
        const rule = { when: when.input.value.trim(), then: list };
        if (num(hold.input.value) !== undefined) rule.for_ms = num(hold.input.value);
        this.op({ op: "add_rule", id: n.id, rule });
      }),
    );
  }

  structureForm(s, sel, n, form) {
    const containers = s.rows.filter((r) => r.row === "node" && r.container && r.id !== n.id);
    const into = el("select", { id: nextId("f"), "data-key": "move-into" }, ...containers.map((r) => el("option", { value: r.id }, r.spoken.split(",")[0])));
    const kind = el("select", { id: nextId("f"), "data-key": "add-kind" }, ...s.kinds.map((k) => el("option", { value: k.kind }, `${k.name}: ${k.about}`)));
    const name = field("Label of the new item", "", { key: "new-label" });
    const parts = [
      el(
        "div",
        { class: "row" },
        this.button("Move earlier", "nudge-up", () => this.op({ op: "nudge", id: n.id, by: -1 })),
        this.button("Move later", "nudge-down", () => this.op({ op: "nudge", id: n.id, by: 1 })),
        this.button("Duplicate", "duplicate", () => this.op({ op: "duplicate", id: n.id })),
        this.button("Remove", "remove", async () => {
          if (await confirmDialog(`Remove ${n.label || n.id} and everything in it?`)) {
            this.sel = null;
            this.node = null;
            this.op({ op: "remove", id: n.id });
          }
        }),
      ),
    ];
    if (containers.length) {
      parts.push(
        el("label", { for: into.id }, "Move into"),
        into,
        this.button("Move", "move", () => this.op({ op: "move_node", id: n.id, parent: into.value })),
      );
    }
    if (sel.container) {
      parts.push(
        el("label", { for: kind.id }, "Kind of item to add inside"),
        kind,
        name.box,
        this.button("Add item", "add-node", async () => {
          const made = await this.act({ make: { what: "node", kind: kind.value, label: name.input.value } }, { quiet: true });
          if (made?.made) this.op({ op: "add_node", parent: n.id, node: made.made });
        }),
      );
    }
    return form("Position and structure", ...parts);
  }

  dashboardSettings(s) {
    const themes = this.app.dashThemes ?? [];
    const theme = el("select", { id: "dash-theme", "data-key": "dash-theme" }, el("option", { value: "" }, "Default"), ...themes.map((t) => el("option", { value: t.id }, t.name)));
    theme.value = s.theme ?? "";
    const rename = field("Name of this dashboard", s.name ?? "", { key: "dash-name" });
    const vname = field("Variable name", "", { key: "var-name" });
    const vlabel = field("Spoken name", "", { key: "var-label" });
    const vdef = field("Starting value, as JSON", "1", { key: "var-default" });
    const scope = el("select", { id: nextId("f"), "data-key": "var-scope" }, ...["screen", "client", "shared"].map((x) => el("option", { value: x }, x)));
    const scr = field("New screen name", "", { key: "new-screen" });
    return el(
      "section",
      { "aria-labelledby": "settings-h" },
      el("h2", { id: "settings-h" }, "Whole dashboard"),
      rename.box,
      this.button("Rename dashboard", "rename-dash", () => this.op({ op: "set_name", name: rename.input.value })),
      el("label", { for: "dash-theme" }, "Theme"),
      theme,
      this.button("Set theme", "set-theme", () => this.op({ op: "set_theme", screen: null, theme: theme.value || null })),
      el("h3", {}, "Variables"),
      s.variables.length
        ? el(
            "ul",
            {},
            ...s.variables.map((v) =>
              el("li", {}, `${v.label || v.name} (${v.name}), reach ${v.scope}, starts at ${JSON.stringify(v.default)} `, this.button(`Remove ${v.name}`, `var-remove ${v.name}`, () => this.op({ op: "remove_variable", name: v.name }))),
            ),
          )
        : el("p", {}, "No variables."),
      vname.box,
      vlabel.box,
      vdef.box,
      el("label", { for: scope.id }, "How far it reaches"),
      scope,
      this.button("Add variable", "add-var", () => {
        let def;
        try {
          def = JSON.parse(vdef.input.value);
        } catch {
          return this.say("The starting value must be JSON, for example 1, true or \"show\".", true);
        }
        this.op({ op: "add_variable", decl: { name: vname.input.value.trim(), label: vlabel.input.value.trim() || vname.input.value.trim(), scope: scope.value, default: def } });
      }),
      el("h3", {}, "Screens"),
      scr.box,
      this.button("Add screen", "add-screen", async () => {
        const made = await this.act({ make: { what: "screen", name: scr.input.value || "New screen" } }, { quiet: true });
        if (made?.made) this.op({ op: "add_screen", screen: made.made });
      }),
    );
  }
}
