// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// The guided surface setup: one plain question at a time. The server holds the questions
// (wizard_cmd in the protocol), so the web page, the command line and later the apps all ask
// the same ones. Options are real radio buttons, so a screen reader says "1 of 3".

import { el } from "./controls.js";

export function wizardScreen({ client, announcer }) {
  const host = el("div", { "data-key": "wizard" });
  const say = (text, urgent = false) => text && announcer.say(text, { urgent });

  const send = async (action, text) => {
    try {
      return await client.wizardCmd(action, text);
    } catch (e) {
      return { ok: false, message: e.message, question: "", options: [] };
    }
  };

  const showQuestion = (r, problem) => {
    const error = el("p", { id: "wiz-error", role: "alert", class: "error" }, problem ?? "");
    let field;
    let focus;
    if (r.options?.length) {
      const name = "wiz-option";
      const radios = r.options.map((o, i) => {
        const input = el("input", { type: "radio", name, id: `wiz-${i + 1}`, value: String(i + 1) });
        return [input, el("div", { class: "check" }, el("label", {}, input, o))];
      });
      radios[0][0].checked = true;
      field = el(
        "fieldset",
        { "aria-describedby": "wiz-error" },
        el("legend", {}, r.question),
        ...radios.map(([, row]) => row),
      );
      field.value = () => radios.find(([i]) => i.checked)?.[0].value ?? "";
      focus = () => radios[0][0].focus();
    } else {
      const input = el("input", { id: "wiz-text", autocomplete: "off", "aria-describedby": "wiz-error" });
      field = el("div", {}, el("label", { for: "wiz-text" }, r.question), input);
      field.value = () => input.value;
      focus = () => input.focus();
    }
    const form = el(
      "form",
      {
        onsubmit: async (e) => {
          e.preventDefault();
          const next = await send("answer", field.value());
          advance(next, next.ok ? undefined : next.message);
        },
      },
      field,
      error,
      el(
        "div",
        { class: "row" },
        el(
          "button",
          {
            type: "button",
            "data-key": "wizard back",
            onclick: async () => {
              const next = await send("back");
              advance(next, next.ok ? undefined : next.message);
            },
          },
          "Back",
        ),
        el(
          "button",
          {
            type: "button",
            "data-key": "wizard cancel",
            onclick: async () => {
              const next = await send("cancel");
              say(next.message);
              start();
            },
          },
          "Cancel setup",
        ),
        el("button", { type: "submit", class: "primary", "data-key": "wizard next" }, "Next"),
      ),
    );
    host.replaceChildren(form);
    focus();
    if (problem) say(problem, true);
  };

  const showDone = (r) => {
    host.replaceChildren(
      el("h2", { tabindex: "-1", id: "wiz-done" }, "Setup finished"),
      el("p", { id: "wiz-note" }, r.message),
      el("label", { for: "wiz-mapping" }, "The surface, as text"),
      el("textarea", { id: "wiz-mapping", readonly: true, rows: "12", "data-key": "wizard mapping" }, r.mapping),
      el("div", { class: "row" }, el("button", { type: "button", onclick: start, "data-key": "wizard again" }, "Set up another surface")),
    );
    document.getElementById("wiz-done").focus();
    say(r.message);
  };

  const advance = (r, problem) => {
    if (r.done) return showDone(r);
    if (!r.question) {
      host.replaceChildren(el("p", {}, r.message || "The setup stopped."), el("button", { type: "button", onclick: start }, "Start again"));
      return;
    }
    showQuestion(r, problem);
  };

  const start = async () => {
    host.replaceChildren(el("p", { role: "status" }, "Starting."));
    advance(await send("start"));
  };

  start();
  return [
    "Set up a control surface",
    el(
      "p",
      {},
      "Answer a few questions and Switchboard writes the surface's settings for you. Nothing changes on your devices.",
    ),
    host,
  ];
}
