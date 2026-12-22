// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// The Snapshots page: save the settings of the whole system, hear what recalling one would
// change, then recall it. The server does the work (snapshot_cmd in the protocol); this page
// only asks and says what came back.

import { confirmDialog, el } from "./controls.js";

/** Splits "bus/, ch/01" into path prefixes. */
export function prefixes(text) {
  return text
    .split(/[,\n]/)
    .map((p) => p.trim())
    .filter(Boolean);
}

/** The scope to send for the typed prefixes and the names checkbox, or nothing for everything. */
export function scopeFor(text, names) {
  const p = prefixes(text);
  if (!p.length && !names) return undefined;
  return { ...(p.length ? { prefixes: p } : {}), ...(names ? { names: true } : {}) };
}

export function snapshotsScreen({ client, announcer }, redraw) {
  const say = (text, urgent = false) => announcer.say(text, { urgent });
  const list = el("ul", { class: "links", "data-key": "snapshot list" });
  const status = el("p", { role: "status", id: "snap-status" }, "Loading the snapshots.");
  const canChange = client.role !== "viewer";

  const run = async (action, name, scope) => {
    try {
      return await client.snapshotCmd(action, name, scope);
    } catch (e) {
      return { ok: false, text: e.message };
    }
  };

  const load = async () => {
    const r = await run("list", "");
    status.textContent = r.text;
    list.replaceChildren(...(r.names ?? []).map(item));
  };

  const item = (name) =>
    el(
      "li",
      {},
      el("p", {}, name),
      el(
        "div",
        { class: "row" },
        el(
          "button",
          {
            type: "button",
            "data-key": `snapshot plan ${name}`,
            onclick: async () => say((await run("plan", name)).text),
          },
          `Hear what ${name} would change`,
        ),
        canChange &&
          el(
            "button",
            {
              type: "button",
              "data-key": `snapshot recall ${name}`,
              onclick: async () => {
                const plan = await run("plan", name);
                if (!plan.ok) return say(plan.text, true);
                if (!(await confirmDialog(`Recall ${name}? ${plan.text} Settings that need confirmation are left alone.`))) return;
                const r = await run("recall", name);
                say(r.text, !r.ok);
              },
            },
            `Recall ${name}`,
          ),
        canChange &&
          el(
            "button",
            {
              type: "button",
              "data-key": `snapshot delete ${name}`,
              onclick: async () => {
                if (!(await confirmDialog(`Delete the snapshot ${name}?`))) return;
                const r = await run("delete", name);
                say(r.text, !r.ok);
                await load();
              },
            },
            `Delete ${name}`,
          ),
      ),
    );

  const name = el("input", { id: "snap-name", autocomplete: "off", "aria-describedby": "snap-name-hint" });
  const only = el("input", { id: "snap-only", autocomplete: "off", "aria-describedby": "snap-only-hint", placeholder: "bus/" });
  const names = el("input", { type: "checkbox", id: "snap-names" });
  const error = el("p", { id: "snap-error", role: "alert", class: "error" });
  const save = async (e) => {
    e.preventDefault();
    error.textContent = "";
    const n = name.value.trim();
    if (!n) {
      error.textContent = "Give the snapshot a name.";
      name.setAttribute("aria-invalid", "true");
      name.focus();
      return;
    }
    name.removeAttribute("aria-invalid");
    const r = await run("save", n, scopeFor(only.value, names.checked));
    if (!r.ok) {
      error.textContent = r.text;
      return;
    }
    say(r.text);
    name.value = "";
    await load();
  };

  load();
  return [
    "Snapshots",
    el(
      "p",
      {},
      "A snapshot keeps the settings of your devices together, so one action puts them back. Recalling never changes settings that need confirmation, such as muting the main mix. It tells you which it left alone.",
    ),
    el("h2", {}, "Saved snapshots"),
    status,
    list,
    canChange
      ? el(
          "form",
          { onsubmit: save, "data-key": "snapshot form" },
          el("h2", {}, "Save the current settings"),
          el("label", { for: "snap-name" }, "Name"),
          el("p", { id: "snap-name-hint" }, "For example Sunday service. Saving with a name that exists replaces it."),
          name,
          el("label", { for: "snap-only" }, "Only these parts, optional"),
          el(
            "p",
            { id: "snap-only-hint" },
            "Paths to include, separated by commas, for example bus/ for the buses only. Leave empty for everything.",
          ),
          only,
          el("div", { class: "check" }, el("label", {}, names, "Include channel names and colours")),
          error,
          el("button", { type: "submit", class: "primary", "data-key": "snapshot save" }, "Save snapshot"),
        )
      : el("p", {}, "This device can only view, so it cannot save or recall snapshots."),
  ];
}
