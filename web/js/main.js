// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// The page: settings, connection state, and which screen is showing. The address after #
// names the screen, so the back button and bookmarks work.

import { Announcer } from "./announcer.js";
import { Client, splitId } from "./client.js";
import { Controls, askText, el } from "./controls.js";
import { DashboardPage } from "./dashboard.js";
import { EditorPage } from "./editor.js";
import { Idle, checkPin, kioskAddress, loadKiosk, pinProblem, saveKiosk, setPin } from "./kiosk.js";
import { snapshotsScreen } from "./snapshots.js";
import { wizardScreen } from "./wizard.js";
import { sourceKey, sourceOf } from "./dashlayout.js";
import { pages, sendsOf, stripFor, stripLabel } from "./pages.js";

const $ = (id) => document.getElementById(id);

/** A small record kept in this browser. Private windows may refuse, and then it lasts until closed. */
function stored(key, defaults) {
  let data = { ...defaults };
  try {
    data = { ...data, ...JSON.parse(localStorage.getItem(key) ?? "{}") };
  } catch {
    // Start from the defaults.
  }
  const save = () => {
    try {
      localStorage.setItem(key, JSON.stringify(data));
    } catch {
      // It still works until the page closes.
    }
  };
  return [data, save];
}

function newId() {
  // randomUUID needs https, which a server on a local network does not have.
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  return `web-${[...bytes].map((b) => b.toString(16).padStart(2, "0")).join("")}`;
}

const [settings, saveSettings] = stored("switchboard-settings", {
  compact: false,
  short: false,
  aloud: false,
  dashTheme: "",
  name: "Web browser",
});
const [saved, savePairing] = stored("switchboard-pairing", { clientId: newId(), token: null });
savePairing();

const announcer = new Announcer({ polite: $("polite"), urgent: $("urgent"), visible: $("latest") });
announcer.aloud = settings.aloud;

const client = new Client({
  url: `${location.protocol === "https:" ? "wss" : "ws"}://${location.host}`,
  name: settings.name,
  saved,
  save: savePairing,
});
const app = { client, announcer, settings, saveSettings };

/** Kiosk mode: kept in this browser. While it is on, nothing but its dashboard can be reached. */
const kiosk = loadKiosk();
let idle = null;
let wakeLock = null;

/** The dashboard on screen now, if any, and what the server offers (loaded once). */
let dash = null;
let dashItems = null;

/** The controls on screen now, and a description of what they were built from. */
let controls = null;
let built = "";

// Where things are.

const address = (...parts) => `#/${parts.map(encodeURIComponent).join("/")}`;

function route() {
  try {
    return location.hash.replace(/^#\/?/, "").split("/").map(decodeURIComponent);
  } catch {
    return [""];
  }
}

const deviceName = (d) => (d.health === "lost" ? `${d.name}, not responding` : d.name);

// Screens. Each returns a title and its contents.

function homeScreen() {
  if (!client.devices.length) {
    return ["Devices", el("p", {}, "The server has no devices yet. Add one to its config file.")];
  }
  return [
    "Devices",
    el("ul", { class: "links" }, ...client.devices.map((d) => linkItem(deviceName(d), [d.id]))),
    el("h2", {}, "Dashboards"),
    el("ul", { class: "links" }, linkItem("Dashboards: layouts, themes and rules", ["dashboards"])),
    el("h2", {}, "Everything together"),
    el(
      "ul",
      { class: "links" },
      linkItem("Snapshots: save and recall the whole system", ["snapshots"]),
      linkItem("Set up a control surface", ["setup"]),
    ),
  ];
}

const setTitle = (text) => {
  $("title").textContent = text;
  document.title = `${text} - Switchboard`;
};

async function loadDashboards() {
  dashItems ??= await client.dashList();
  app.dashThemes = dashItems.themes;
  return dashItems;
}

const isAdmin = () => client.role === "admin";

/** Makes a copy of a dashboard on the server for editing, and opens the editor on it. */
async function copyToEdit(source, suggested) {
  const name = await askText("Make my own copy", "Name for your copy", suggested);
  if (!name) return;
  try {
    const r = await client.dashEdit({ duplicate: { source, name } });
    if (r.error) throw new Error(r.error);
    dashItems = null;
    announcer.say(r.said);
    location.hash = address("edit", r.state.file);
  } catch (e) {
    announcer.say(e.message, { urgent: true });
  }
}

/** Every dashboard the server offers, and a theme to see them in. */
function dashboardsScreen() {
  const host = el("div", {}, el("p", { role: "status" }, "Loading the dashboards."));
  const mixers = () => client.devices.filter((d) => pages(client.trees.get(d.id)).some((p) => p.id === "inputs"));
  loadDashboards()
    .then((items) => {
      const link = (key, name, about) =>
        el(
          "li",
          {},
          el("a", { href: address("dash", key), "data-key": `dash ${key}` }, name),
          about && el("p", { class: "about" }, about),
        );
      const copy = (source, name) =>
        isAdmin() &&
        el("button", { type: "button", "data-key": `copy ${sourceKey(source)}`, onclick: () => copyToEdit(source, `My ${name}`) }, `Make my own copy of ${name} to edit`);
      const built = items.builtins.flatMap((b) =>
        mixers().map((d) => {
          const source = { builtin: b.id, device: d.id };
          const name = mixers().length > 1 ? `${b.name}, ${d.name}` : b.name;
          const li = link(sourceKey(source), name, b.about);
          li.append(copy(source, name) || "");
          return li;
        }),
      );
      const files = items.files.map((f) => {
        const li = link(sourceKey({ file: f.file }), f.name, f.file);
        if (isAdmin()) li.append(el("a", { href: address("edit", f.file), class: "linkbutton", "data-key": `edit ${f.file}` }, `Edit ${f.name}`));
        return li;
      });
      host.replaceChildren(
        el("h2", {}, "Built in"),
        built.length ? el("ul", { class: "links" }, ...built) : el("p", {}, "No mixer is connected, so the built-in dashboards have nothing to show."),
        el("h2", {}, "Saved on the server"),
        files.length
          ? el("ul", { class: "links" }, ...files)
          : el("p", {}, "No dashboard files yet. Put dashboard files, ending in .json, in the dashboards folder beside the server's config file."),
      );
    })
    .catch((e) => host.replaceChildren(el("p", { role: "alert", class: "error" }, e.message)));
  return ["Dashboards", host];
}

/** Choosing a dashboard and a PIN for a wall panel. */
function kioskScreen() {
  const host = el("div", {}, el("p", { role: "status" }, "Loading the dashboards."));
  loadDashboards()
    .then((items) => {
      const mixers = client.devices.filter((d) => pages(client.trees.get(d.id)).some((p) => p.id === "inputs"));
      const options = [
        ...items.builtins.flatMap((b) => mixers.map((d) => [sourceKey({ builtin: b.id, device: d.id }), mixers.length > 1 ? `${b.name}, ${d.name}` : b.name])),
        ...items.files.map((f) => [sourceKey({ file: f.file }), f.name]),
      ];
      const pick = el("select", { id: "k-source", "data-key": "kiosk source" }, ...options.map(([v, t]) => el("option", { value: v }, t)));
      pick.value = kiosk.source || options[0]?.[0] || "";
      const text = (id, label, value, hint, key) => {
        const input = el("input", { id, "aria-describedby": `${id}-h`, "data-key": key, autocomplete: "off" });
        input.value = value;
        return [input, el("div", { class: "field" }, el("label", { for: id }, label), input, el("p", { id: `${id}-h`, class: "hint" }, hint))];
      };
      const [screenIn, screenBox] = text("k-screen", "Screen to show", kiosk.screen, "Leave empty for the dashboard's first screen.", "kiosk screen");
      const [homeIn, homeBox] = text("k-home", "Home view", kiosk.home, "The view to return to when idle. Leave empty for the first.", "kiosk home");
      const [idleIn, idleBox] = text("k-idle", "Seconds idle before returning home", String(kiosk.idleSeconds), "0 means never.", "kiosk idle");
      const dim = el("input", { type: "checkbox", id: "k-dim", "data-key": "kiosk dim" });
      dim.checked = kiosk.dim;
      const [pinIn, pinBox] = text("k-pin", kiosk.pin ? "New PIN, or leave empty to keep the one you have" : "PIN to leave kiosk mode", "", "4 to 12 digits.", "kiosk pin");
      pinIn.setAttribute("type", "password");
      pinIn.setAttribute("inputmode", "numeric");
      pinIn.setAttribute("autocomplete", "new-password");
      const error = el("p", { role: "alert", class: "error" });
      const start = () => {
        const typed = pinIn.value.trim();
        const bad = typed || !kiosk.pin ? pinProblem(typed) : "";
        if (!pick.value) return void (error.textContent = "There is no dashboard to show.");
        if (bad) return void (error.textContent = bad);
        const seconds = Number(idleIn.value);
        if (!Number.isFinite(seconds) || seconds < 0) return void (error.textContent = "Seconds idle must be 0 or more.");
        Object.assign(kiosk, { source: pick.value, screen: screenIn.value.trim(), home: homeIn.value.trim(), idleSeconds: seconds, dim: dim.checked, enabled: true });
        if (typed) setPin(kiosk, typed, crypto.getRandomValues(new Uint8Array(8)).reduce((a, b) => a + b.toString(16).padStart(2, "0"), ""));
        saveKiosk(kiosk);
        applyKiosk();
        announcer.say("Kiosk mode is on. To leave it, use the Leave kiosk mode button and enter the PIN.");
        location.hash = kioskAddress(kiosk);
        draw({ moved: true });
      };
      const form = el("form", { onsubmit: (e) => (e.preventDefault(), start()) });
      form.append(
        el("p", {}, "A wall panel shows one dashboard, full screen. Nobody can leave it without the PIN. Idle returns to the home view and can dim the screen. The PIN lives in this browser only, so also lock the device to the browser."),
        el("div", { class: "field" }, el("label", { for: "k-source" }, "Dashboard"), pick),
        screenBox,
        homeBox,
        idleBox,
        el("div", { class: "check" }, el("label", {}, dim, "Dim the screen when idle")),
        pinBox,
        error,
        el("button", { type: "submit", class: "primary", "data-key": "kiosk start" }, "Start kiosk mode"),
      );
      host.replaceChildren(form);
    })
    .catch((e) => host.replaceChildren(el("p", { role: "alert", class: "error" }, e.message)));
  return ["Kiosk mode setup", host];
}

/** Asks for the PIN, and leaves kiosk mode if it is right. */
async function leaveKiosk() {
  const pin = await askText("Leave kiosk mode", "PIN");
  if (pin === undefined) return;
  if (!checkPin(kiosk, pin)) {
    announcer.say("That PIN is not right.", { urgent: true });
    return;
  }
  kiosk.enabled = false;
  saveKiosk(kiosk);
  applyKiosk();
  announcer.say("Kiosk mode is off.");
  location.hash = address("settings");
}

/** Turns the kiosk's page-level behaviour on or off to match the setting. */
function applyKiosk() {
  document.body.classList.toggle("kiosk", kiosk.enabled);
  idle?.stop();
  idle = null;
  wakeLock?.release?.().catch(() => {});
  wakeLock = null;
  $("kiosk-leave").hidden = !kiosk.enabled;
  if (!kiosk.enabled) {
    document.body.classList.remove("dim");
    return;
  }
  idle = new Idle({
    seconds: kiosk.idleSeconds,
    onIdle: () => {
      if (kiosk.dim) document.body.classList.add("dim");
      const home = kioskAddress(kiosk);
      if (location.hash !== home) location.hash = home;
    },
    onWake: () => document.body.classList.remove("dim"),
  });
  navigator.wakeLock?.request("screen").then((l) => (wakeLock = l)).catch(() => {});
}

/** While kiosk mode is on, only its dashboard may be shown. */
function kioskGuard() {
  if (!kiosk.enabled) return false;
  const [first, key] = route();
  if (first === "dash" && key === kiosk.source) return false;
  location.hash = kioskAddress(kiosk);
  return true;
}

/** The list-based editor for a dashboard file on the server. */
function editScreen() {
  const [, file] = route();
  const host = el("div", { class: "dash-host" });
  if (!isAdmin()) return ["Edit dashboard", el("p", {}, "Only an admin can edit dashboards. Ask for this device to be made an admin.")];
  loadDashboards()
    .then(() => {
      dash = new EditorPage(app, { file: file ?? "", host, title: setTitle });
      return dash.start();
    })
    .catch((e) => host.replaceChildren(el("p", { role: "alert", class: "error" }, e.message)));
  return ["Edit dashboard", host];
}

/** One dashboard. The server resolves the view; the page draws it. */
function dashboardScreen() {
  const [, key, screenId, viewId] = route();
  const source = sourceOf(key);
  if (!source) return ["Dashboards", el("p", {}, "That is not a dashboard."), linkItem("All dashboards", ["dashboards"])];
  const host = el("div", { class: "dash-host" }, el("p", { role: "status" }, "Loading the dashboard."));
  const go = (s, v) => (location.hash = address("dash", key, s, v));
  loadDashboards()
    .then((items) => {
      if (source.file && isAdmin() && !kiosk.enabled) {
        host.before(el("p", {}, el("a", { href: address("edit", source.file), "data-key": "edit this" }, "Edit this dashboard")));
      }
      dash = new DashboardPage(app, { source, screen: screenId ?? "", view: viewId ?? "", go, title: setTitle, host, themes: items.themes });
      return dash.start();
    })
    .catch((e) => host.replaceChildren(el("p", { role: "alert", class: "error" }, e.message)));
  return ["Dashboard", host];
}

const linkItem = (text, to) => el("li", {}, el("a", { href: address(...to), "data-key": to.join(" ") }, text));

function deviceScreen(device, tree) {
  const list = pages(tree);
  const links = (some) => el("ul", { class: "links" }, ...some.map((p) => linkItem(p.title, [device.id, p.id])));
  const sends = list.filter((p) => p.sends);
  return [
    deviceName(device),
    links(list.filter((p) => !p.sends)),
    sends.length > 0 && el("h2", {}, "Sends on faders"),
    sends.length > 0 && links(sends),
  ];
}

function pageScreen(device, tree, page) {
  if (page.scenes) {
    const scenes = tree.params.filter((p) => p.kind === "trigger" && p.group.split("/")[0] === "scene");
    if (!scenes.length) return [page.title, el("p", {}, "No named scenes on this device.")];
    return [page.title, el("ul", { class: "links" }, ...scenes.map((d) => el("li", {}, controls.control(d))))];
  }
  if (page.group) return [page.title, ...groupContents(tree, page.group, 2)];
  // Layouts differ only where there is a fader, so mute groups are always buttons.
  return [
    page.title,
    el(
      "ul",
      { class: "strips" },
      ...page.strips.map((s) =>
        controls.strip(s, settings.compact, s.details && s.fader && address(device.id, "strip", s.details)),
      ),
    ),
  ];
}

/** A group's own controls, then each group inside it under a heading. */
function groupContents(tree, path, level) {
  const own = tree.paramsOf(path).map((d) => controls.control(d));
  const inner = tree.children(path).flatMap((g) => {
    const contents = groupContents(tree, g.path, Math.min(level + 1, 6));
    return contents.length ? [el(`h${level}`, {}, g.name), ...contents] : [];
  });
  return [...(own.length ? [el("div", { class: "controls" }, ...own)] : []), ...inner];
}

function stripScreen(tree, path) {
  const s = stripFor(tree, path);
  if (!s) return null;
  const used = [s.fader, s.mute, s.solo, s.pan];
  const rest = tree.paramsOf(path).filter((p) => !used.includes(p.path));
  const sends = sendsOf(tree, path);
  return [
    stripLabel(s),
    el("ul", { class: "strips" }, controls.strip({ ...s, name: s.name, number: "main controls" }, false)),
    rest.length > 0 && el("h2", {}, "More"),
    rest.length > 0 && el("div", { class: "controls" }, ...rest.map((d) => controls.control(d))),
    sends.length > 0 && el("h2", {}, "Sends"),
    sends.length > 0 && el("ul", { class: "strips" }, ...sends.map((x) => controls.strip(x, settings.compact))),
  ];
}

function check(text, key, hint, after) {
  const box = el("input", {
    type: "checkbox",
    "data-key": key,
    "aria-describedby": `${key}-hint`,
    onchange: () => {
      settings[key] = box.checked;
      saveSettings();
      after?.();
    },
  });
  box.checked = settings[key];
  return el("div", { class: "check" }, el("label", {}, box, text), el("p", { id: `${key}-hint` }, hint));
}

function settingsScreen() {
  const aloud = () => {
    announcer.aloud = settings.aloud;
    if (!settings.aloud) globalThis.speechSynthesis?.cancel();
    announcer.say(settings.aloud ? "Speaking aloud is on." : "Speaking aloud is off.");
  };
  const name = el("input", {
    id: "device-name",
    maxlength: 40,
    autocomplete: "off",
    onchange: () => {
      settings.name = name.value.trim() || "Web browser";
      client.name = settings.name;
      saveSettings();
    },
  });
  name.value = settings.name;
  const key = (k, what) => [el("dt", {}, k), el("dd", {}, what)];
  return [
    "Settings",
    check(
      "Compact strips",
      "compact",
      "Each channel is one slider that also says if it is muted or soloed. The keys below do the rest.",
    ),
    check("Short values", "short", "Says minus 12 instead of minus 12.5 dB."),
    check("Speak aloud", "aloud", "Uses this browser's voice. Leave it off if you use a screen reader.", aloud),
    el("label", { for: "device-name" }, "Name of this browser, shown on the server when pairing"),
    name,
    el("h2", {}, "Keys on a channel's slider"),
    el(
      "dl",
      {},
      ...key("Arrow keys", "One fine step"),
      ...key("Page Up, Page Down, or Shift with an arrow", "One coarse step"),
      ...key("Enter", "Type an exact value"),
      ...key("M", "Mute, or turn a send on or off"),
      ...key("S", "Solo"),
      ...key("L and R", "Pan left and right"),
      ...key("V", "Speak the peak level"),
      ...key("J and K", "Next and previous channel"),
    ),
    el("h2", {}, "Wall panel"),
    el("ul", { class: "links" }, linkItem("Kiosk mode setup", ["kiosk"])),
    el("h2", {}, "This browser"),
    el("button", { type: "button", "data-key": "unpair", onclick: unpair }, "Forget this pairing"),
    el("p", {}, "You will need a new pairing code from the server to connect again."),
  ];
}

function unpair() {
  client.keep({ token: null });
  client.close();
  location.hash = "";
  client.connect();
}

function messagesScreen() {
  return [
    "Messages",
    announcer.log.length
      ? el("ol", {}, ...announcer.log.map((t) => el("li", {}, t)))
      : el("p", {}, "There have been no messages yet."),
  ];
}

function pairScreen() {
  const error = el("p", { id: "pair-error", role: "alert", class: "error" });
  const code = el("input", {
    id: "code",
    inputmode: "numeric",
    autocomplete: "one-time-code",
    "aria-describedby": "pair-hint pair-error",
  });
  client.on("pairError", (text) => {
    error.textContent = text;
    code.setAttribute("aria-invalid", "true");
    code.select();
    code.focus();
  });
  const submit = (e) => {
    e.preventDefault();
    const digits = code.value.replace(/\D/g, "");
    error.textContent = digits.length === 6 ? "" : "The code has 6 digits.";
    if (digits.length === 6) client.pair(digits);
    else code.focus();
  };
  return [
    "Pair with the server",
    el("p", { id: "pair-hint" }, pairText),
    el(
      "form",
      { onsubmit: submit },
      el("label", { for: "code" }, "Pairing code"),
      code,
      error,
      el("button", { type: "submit", class: "primary" }, "Pair"),
    ),
  ];
}

let pairText = "";

/** The screen for the address, as [title, ...contents]. */
function screen() {
  if (client.state === "pairing") return pairScreen();
  const [first, second, third] = route();
  if (first === "settings") return settingsScreen();
  if (first === "messages") return messagesScreen();
  if (first === "dashboards") return dashboardsScreen();
  if (first === "dash") return dashboardScreen();
  if (first === "edit") return editScreen();
  if (first === "kiosk") return kioskScreen();
  if (first === "snapshots") return snapshotsScreen(app);
  if (first === "setup") return wizardScreen(app);
  const device = client.devices.find((d) => d.id === first);
  const tree = device && client.trees.get(first);
  if (!tree) return homeScreen();
  if (second === "strip") return stripScreen(tree, third) ?? deviceScreen(device, tree);
  const page = pages(tree).find((p) => p.id === second);
  return page ? pageScreen(device, tree, page) : deviceScreen(device, tree);
}

/** Links to the other screens, with the current one marked. */
function navigation() {
  const here = location.hash || "#/";
  const [first] = route();
  const device = client.devices.find((d) => d.id === first);
  const links = [["Devices", address()]];
  if (device) {
    links.push([device.name, address(device.id)]);
    for (const p of pages(client.trees.get(device.id))) {
      if (!p.sends) links.push([p.title, address(device.id, p.id)]);
    }
  }
  links.push(["Dashboards", address("dashboards")], ["Snapshots", address("snapshots")], ["Settings", address("settings")], ["Messages", address("messages")]);
  $("nav-list").replaceChildren(
    ...links.map(([text, href]) =>
      el("li", {}, el("a", { href, "data-key": `nav ${href}`, "aria-current": here === href && "page" }, text)),
    ),
  );
}

/**
 * Draws the screen. After moving to another screen focus goes to its heading, so a screen
 * reader says where you are; after a redraw it goes back to the control it was on.
 */
function draw({ moved = false } = {}) {
  if (client.state !== "pairing" && kioskGuard()) return;
  const [first] = route();
  dash?.stop();
  dash = null;
  controls = client.trees.has(first) ? new Controls(app, first) : null;
  const key = document.activeElement?.dataset?.key;
  if (client.state !== "pairing") client.on("pairError", null);
  const [title, ...contents] = screen();
  built = shape();
  $("title").textContent = title;
  document.title = `${title} - Switchboard`;
  $("content").replaceChildren(...contents.filter(Boolean));
  $("nav").hidden = client.state === "pairing" || !client.devices.length;
  if (!$("nav").hidden) navigation();
  if (moved) {
    $("title").focus();
    scrollTo(0, 0);
  } else if (key) {
    [...document.querySelectorAll("[data-key]")].find((e) => e.dataset.key === key)?.focus();
  }
}

/** Everything the screen is built from except values, to tell whether it must be redrawn. */
function shape() {
  const tree = client.trees.get(route()[0]);
  return JSON.stringify([client.state === "pairing", client.devices, tree?.groups, tree?.params]);
}

const redraw = () => shape() !== built && draw();

// What the connection does.

let wasOnline = false;

client.on("state", (state, text) => {
  const words = {
    connecting: "Connecting to the server.",
    pairing: "Not paired yet.",
    online: "Connected.",
    offline: text || (client.closed ? "Not connected." : "Not connected to the server. Trying again."),
  };
  $("status").textContent = words[state];
  document.body.dataset.state = state;
  if (state === "online") {
    if (wasOnline) announcer.say("Connected to the server again.");
    const pairing = document.body.dataset.drawn !== "online";
    document.body.dataset.drawn = "online";
    draw({ moved: pairing });
    wasOnline = true;
  } else if (state === "pairing") {
    pairText = text;
    wasOnline = false;
    document.body.dataset.drawn = "pairing";
    draw({ moved: true });
  } else if (state === "offline") {
    // Once, not at every attempt.
    if (wasOnline && document.body.dataset.lost !== "yes") announcer.say(words.offline, { urgent: true });
    if (text) announcer.say(text, { urgent: true });
  }
  if (state === "offline") document.body.dataset.lost = "yes";
  if (state === "online" || state === "pairing") document.body.dataset.lost = "";
});
client.on("value", (id) => {
  const [device, path] = splitId(id);
  if (controls?.device === device) controls.changed(path);
  dash?.changed(device, path);
});
client.on("vars", (names) => dash?.varsChanged(names));
client.on("tree", redraw);
client.on("devices", redraw);
client.on("announce", (a) => announcer.announce(a));
client.on("error", (text) => announcer.say(text, { urgent: true }));

addEventListener("hashchange", () => client.state !== "pairing" && draw({ moved: true }));
addEventListener("online", () => client.wake());
document.addEventListener("visibilitychange", () => document.visibilityState === "visible" && client.wake());
// The skip link must not change the address, which names the screen.
$("skip").addEventListener("click", (e) => {
  e.preventDefault();
  $("title").focus();
});

$("kiosk-leave").addEventListener("click", leaveKiosk);
applyKiosk();
client.connect();
