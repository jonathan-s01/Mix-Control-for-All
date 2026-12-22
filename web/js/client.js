// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// The sync protocol (spec section 14): connecting, pairing, reconnecting, a copy of every
// device's tree and values, and requests with replies. No page code here.

export const PROTOCOL = "1.0";
/** Waits between attempts to reconnect. The last one repeats. */
export const BACKOFF = [1000, 2000, 5000, 10000];
const REPLY_TIMEOUT = 3000;
/** A meter is spoken as the peak over this long. */
export const METER_WINDOW = 1000;
const METER_LINGER = 10000;

/** A device's groups and parameters, in reading order. */
export class Tree {
  constructor({ groups, params }) {
    this.groups = groups;
    this.params = params;
    this.byPath = new Map(params.map((p) => [p.path, p]));
    this.groupByPath = new Map(groups.map((g) => [g.path, g]));
  }
  param(path) {
    return this.byPath.get(path);
  }
  group(path) {
    return this.groupByPath.get(path);
  }
  /** Groups directly inside another, or at the top for null. */
  children(parent) {
    return this.groups.filter((g) => (g.parent ?? null) === parent);
  }
  /** Parameters that belong to a group itself, not to groups inside it. */
  paramsOf(group) {
    return this.params.filter((p) => p.group === group);
  }
}

/** Splits "x32-main:ch/01/fader" into device and path. */
export function splitId(id) {
  const i = id.indexOf(":");
  return [id.slice(0, i), id.slice(i + 1)];
}

/**
 * One connection to the server, kept open.
 *
 * Events, set with on(name, fn):
 * - state(state, text): "connecting", "pairing", "online" or "offline"
 * - pairError(text): the code was refused
 * - tree(device), devices(): the devices or their parameters changed
 * - value(id): a value changed
 * - announce(announcement): something to say
 * - error(text): a problem that no request was waiting for
 */
export class Client {
  constructor({ url, name, saved, save, Socket = globalThis.WebSocket }) {
    this.url = url;
    this.name = name;
    /** {clientId, token}, kept between visits by `save`. */
    this.saved = saved;
    this.save = save;
    this.Socket = Socket;
    this.handlers = {};
    this.state = "offline";
    this.devices = [];
    this.trees = new Map();
    /** What to show: the server's values, with changes on their way laid over them. */
    this.values = new Map();
    this.serverValues = new Map();
    this.waiting = new Map();
    this.sets = new Map();
    this.meters = new Map();
    this.failures = 0;
    this.lastTxn = 0;
    /** Shared dashboard variables, as the server keeps them. */
    this.sharedVars = new Map();
    this.dashWaiting = new Map();
    this.lastDash = 0;
  }

  on(name, fn) {
    this.handlers[name] = fn;
  }

  emit(name, ...args) {
    this.handlers[name]?.(...args);
  }

  setState(state, text = "") {
    this.state = state;
    this.emit("state", state, text);
  }

  connect() {
    clearTimeout(this.retry);
    this.closed = false;
    this.setState("connecting");
    let ws;
    try {
      ws = new this.Socket(this.url);
    } catch {
      this.lost();
      return;
    }
    this.ws = ws;
    // A socket that has been replaced must not change anything.
    const mine = (fn) => (e) => this.ws === ws && fn(e);
    ws.onopen = mine(() =>
      this.send({
        type: "hello",
        protocol: PROTOCOL,
        client_id: this.saved.clientId,
        device_name: this.name,
        ...(this.saved.token ? { token: this.saved.token } : {}),
        caps: { platform: "web", tts_available: "speechSynthesis" in globalThis },
      }),
    );
    ws.onmessage = mine((e) => this.receive(JSON.parse(e.data)));
    ws.onclose = mine(() => this.lost());
  }

  /** Tries again now, for example when the phone wakes up. */
  wake() {
    if (this.state === "offline" && !this.closed) this.connect();
  }

  /** Disconnects and stays that way. */
  close() {
    this.closed = true;
    clearTimeout(this.retry);
    const ws = this.ws;
    this.ws = null;
    ws?.close();
    this.lost();
  }

  lost() {
    this.ws = null;
    for (const w of [...this.waiting.values(), ...this.dashWaiting.values()]) {
      w.reject(new Error("The connection to the server was lost."));
    }
    this.waiting.clear();
    this.dashWaiting.clear();
    clearTimeout(this.meterStop);
    this.meterId = null;
    this.setState("offline", this.refusal);
    if (!this.closed && !this.refusal) {
      const wait = BACKOFF[Math.min(this.failures++, BACKOFF.length - 1)];
      this.retry = setTimeout(() => this.connect(), wait);
    }
  }

  send(m) {
    this.ws?.send(JSON.stringify(m));
  }

  pair(code) {
    this.send({ type: "pair", code });
  }

  receive(m) {
    switch (m.type) {
      case "pairing_required":
        this.keep({ token: null });
        this.setState("pairing", m.text);
        break;
      case "paired":
        this.keep({ token: m.token });
        break;
      case "welcome":
        this.role = m.role;
        this.send({ type: "subscribe", scopes: ["*"] });
        break;
      case "snapshot":
        this.snapshot(m);
        break;
      case "delta":
        for (const c of m.changes) this.serverValue(c.param, c.value);
        for (const c of m.changes) if (c.txn) this.settle(c.txn, { value: c.value });
        break;
      case "confirm_required":
        this.settle(m.txn, { confirm: m.confirm_token, text: m.text });
        break;
      case "announce":
        // A trigger's "done" carries the request's txn as its key.
        if (!this.settle(m.announcement.coalesce_key, {})) this.emit("announce", m.announcement);
        break;
      case "health": {
        const d = this.devices.find((x) => x.id === m.device);
        if (d) d.health = m.state;
        this.emit("devices");
        break;
      }
      case "meters":
        for (const f of m.frames) {
          if (!this.meters.has(f.param)) this.meters.set(f.param, []);
          this.meters.get(f.param).push([Date.now(), f.db]);
        }
        break;
      case "vars":
        for (const [k, v] of Object.entries(m.values)) this.sharedVars.set(k, v);
        this.emit("vars", Object.keys(m.values));
        break;
      case "dash_items":
        this.settleDash("items", m);
        break;
      case "dash_graphed":
        this.settleDash(`graph${m.req}`, m);
        break;
      case "dash_edited":
        this.settleDash(`edit${m.req}`, m);
        break;
      case "dash_resolved":
        this.settleDash(m.req, m);
        break;
      case "snapshot_reply":
        this.settleDash(`snap${m.req}`, m);
        break;
      case "wizard_reply":
        this.settleDash(`wiz${m.req}`, m);
        break;
      case "error":
        this.refused(m);
        break;
    }
  }

  settleDash(key, reply) {
    const w = this.dashWaiting.get(key);
    if (!w) return;
    this.dashWaiting.delete(key);
    w.resolve(reply);
  }

  /** The dashboards the server offers: {builtins, files, themes}. */
  dashList() {
    return this.dashRequest("items", { type: "dash_list" });
  }

  /**
   * Asks the server to resolve one view of a dashboard against the live values. `source` is
   * {builtin, device} or {file}. A newer request for the same screen replaces an older one.
   */
  dashView({ source, theme, screen, view, variables, pages }) {
    const req = ++this.lastDash;
    return this.dashRequest(req, {
      type: "dash_view",
      req,
      source,
      ...(theme ? { theme } : {}),
      screen: screen ?? "",
      view: view ?? "",
      variables: variables ?? {},
      pages: pages ?? {},
    });
  }

  /** The EQ, compressor or gate of one strip, as the apps draw it: {view} or {view: null}. */
  dashGraph(device, strip, section) {
    const req = ++this.lastDash;
    return this.dashRequest(`graph${req}`, { type: "dash_graph", req, device, strip, section });
  }

  /** Edits a dashboard file on the server (admins). See DashEdit in the protocol. */
  dashEdit(action) {
    const req = ++this.lastDash;
    return this.dashRequest(`edit${req}`, { type: "dash_edit", req, action });
  }

  /** A whole-system snapshot command: list, save, plan, recall or delete. Resolves to the reply. */
  snapshotCmd(action, name = "", scope) {
    const req = ++this.lastDash;
    return this.dashRequest(`snap${req}`, {
      type: "snapshot_cmd",
      req,
      action,
      name,
      ...(scope ? { scope } : {}),
    });
  }

  /** A step of the guided surface setup: start, answer, back or cancel. Resolves to the reply. */
  wizardCmd(action, text = "") {
    const req = ++this.lastDash;
    return this.dashRequest(`wiz${req}`, { type: "wizard_cmd", req, action, text });
  }

  dashRequest(key, message) {
    if (this.state !== "online") return Promise.reject(new Error("Not connected to the server."));
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.dashWaiting.delete(key);
        reject(new Error("The server did not reply in time."));
      }, REPLY_TIMEOUT * 2);
      const done = (fn) => (x) => {
        clearTimeout(timer);
        fn(x);
      };
      this.dashWaiting.set(key, { resolve: done(resolve), reject: done(reject) });
      this.send(message);
    });
  }

  /** Sets a shared dashboard variable on the server, which tells every screen. */
  setShared(name, value) {
    this.sharedVars.set(name, value);
    this.send({ type: "var_set", name, value });
  }

  refused(m) {
    const w = this.waiting.get(m.txn);
    if (w) {
      this.waiting.delete(m.txn);
      w.reject(new Error(m.message));
    } else if (m.code === "protocol_mismatch") {
      // Trying again cannot help.
      this.refusal = m.message;
    } else if (this.state === "pairing") {
      this.emit("pairError", m.message);
    } else {
      this.emit("error", m.message);
    }
  }

  keep(change) {
    Object.assign(this.saved, change);
    this.save(this.saved);
  }

  /** Either everything, or one device whose parameters changed. */
  snapshot(m) {
    const first = this.state !== "online";
    if (first) {
      this.devices = m.devices;
      this.trees.clear();
      this.values.clear();
      this.serverValues.clear();
    }
    for (const d of m.devices) {
      const i = this.devices.findIndex((x) => x.id === d.id);
      if (i < 0) this.devices.push(d);
      else this.devices[i] = d;
      this.trees.set(d.id, new Tree(m.trees[d.id] ?? { groups: [], params: [] }));
      for (const id of this.serverValues.keys()) {
        if (splitId(id)[0] === d.id && !(id in m.values)) {
          this.serverValues.delete(id);
          this.values.delete(id);
        }
      }
    }
    for (const [id, v] of Object.entries(m.values)) {
      this.serverValues.set(id, v);
      if (!this.sets.has(id)) this.values.set(id, v);
    }
    if (first) {
      this.failures = 0;
      this.setState("online");
    } else {
      for (const d of m.devices) this.emit("tree", d.id);
    }
  }

  serverValue(id, value) {
    this.serverValues.set(id, value);
    // While this page is changing it, the newest change here stays on show.
    if (!this.sets.has(id)) this.show(id, value);
  }

  show(id, value) {
    if (this.values.has(id) && this.values.get(id) === value) return;
    if (value === undefined) this.values.delete(id);
    else this.values.set(id, value);
    this.emit("value", id);
  }

  param(id) {
    const [device, path] = splitId(id);
    return this.trees.get(device)?.param(path);
  }

  /** Sends a message and waits for its reply: {value}, {confirm, text} or {}. */
  request(m) {
    if (this.state !== "online") return Promise.reject(new Error("Not connected to the server."));
    const txn = `w${++this.lastTxn}`;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.waiting.delete(txn);
        reject(new Error("The server did not reply in time."));
      }, REPLY_TIMEOUT);
      const done = (fn) => (x) => {
        clearTimeout(timer);
        fn(x);
      };
      this.waiting.set(txn, { resolve: done(resolve), reject: done(reject) });
      this.send({ ...m, txn });
    });
  }

  settle(txn, reply) {
    const w = this.waiting.get(txn);
    if (!w) return false;
    this.waiting.delete(txn);
    w.resolve(reply);
    return true;
  }

  /**
   * Changes a value. It shows at once. While one change is on its way, only the newest of any
   * later ones is sent, so holding a key down or dragging never builds up a queue.
   * `confirm(text)` is asked, and may wait, if the change needs confirming. Resolves to false
   * if the answer was no.
   */
  async set(id, value, confirm) {
    this.show(id, value);
    const running = this.sets.get(id);
    if (running) {
      running.next = { value };
      return running.promise;
    }
    const job = { next: { value } };
    this.sets.set(id, job);
    job.promise = this.runSet(id, job, confirm).finally(() => {
      this.sets.delete(id);
      // The device may have rounded it, or refused it.
      this.show(id, this.serverValues.get(id));
    });
    return job.promise;
  }

  async runSet(id, job, confirm) {
    while (job.next) {
      const m = { type: "set", param: id, value: job.next.value };
      job.next = null;
      if (!(await this.confirmed(m, confirm))) return false;
    }
    return true;
  }

  trigger(id, confirm) {
    return this.confirmed({ type: "trigger", param: id }, confirm);
  }

  async confirmed(m, confirm) {
    const r = await this.request(m);
    if (!r.confirm) return true;
    // It has not happened yet, so do not show that it has.
    if (m.type === "set") this.show(m.param, this.serverValues.get(m.param));
    if (!(await confirm(r.text))) return false;
    const again = await this.request({ ...m, confirm_token: r.confirm });
    if (again.confirm) throw new Error("That took too long to confirm. Try again.");
    return true;
  }

  /**
   * The peak over the last second of a meter, in dBFS; null is silence. The first reading
   * takes about a second. Meters stop 10 seconds after the last one asked for.
   */
  async meterPeak(id) {
    if (this.state !== "online") throw new Error("Not connected to the server.");
    clearTimeout(this.meterStop);
    this.meterStop = setTimeout(() => {
      this.meterId = null;
      this.send({ type: "meter_watch", params: [] });
    }, METER_LINGER);
    if (this.meterId !== id) {
      this.meterId = id;
      this.meters.clear();
      this.send({ type: "meter_watch", params: [id] });
      this.meterReady = new Promise((r) => setTimeout(r, METER_WINDOW + 250));
    }
    await this.meterReady;
    const since = Date.now() - METER_WINDOW;
    const recent = (this.meters.get(id) ?? []).filter(([t]) => t >= since);
    this.meters.set(id, recent);
    if (!recent.length) throw new Error("No meter readings arrived.");
    return recent.reduce((peak, [, db]) => (db === null ? peak : Math.max(peak ?? db, db)), null);
  }
}
