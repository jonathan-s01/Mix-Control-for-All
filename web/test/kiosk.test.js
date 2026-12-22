// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

import assert from "node:assert/strict";
import { test } from "node:test";

import { Idle, checkPin, kioskAddress, pinProblem, setPin, sha256 } from "../js/kiosk.js";

test("sha256 matches the known answers", () => {
  assert.equal(sha256(""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
  assert.equal(sha256("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
  assert.equal(sha256("admin-test-token"), "1d4f144f52846450e02414b4f60277722e181fe96d30a2392aef2a7838a6aeae");
  const long = "a".repeat(1000);
  assert.equal(sha256(long), "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3");
});

test("a PIN is stored salted and checked", () => {
  const k = {};
  setPin(k, "2468", "salty");
  assert.notEqual(k.pin, sha256("2468"));
  assert.equal(checkPin(k, "2468"), true);
  assert.equal(checkPin(k, "2469"), false);
  assert.equal(checkPin({}, ""), false);
  assert.ok(pinProblem("12"));
  assert.ok(pinProblem("12ab"));
  assert.equal(pinProblem("1234"), "");
});

test("the kiosk address names its dashboard, screen and home view", () => {
  assert.equal(kioskAddress({ source: "builtin~focus~x32", screen: "", home: "mix" }), "#/dash/builtin~focus~x32//mix");
});

function fake() {
  const listeners = {};
  let time = 0;
  const timers = [];
  const target = {
    addEventListener: (t, f) => (listeners[t] = f),
    removeEventListener: () => {},
  };
  return {
    target,
    listeners,
    advance(ms) {
      time += ms;
      for (const t of timers.splice(0)) (t.at <= time ? t.fn : () => timers.push(t))();
    },
    now: () => time,
    setTimer: (fn, ms) => {
      const t = { fn, at: time + ms };
      timers.push(t);
      return t;
    },
    clearTimer: (t) => {
      const i = timers.indexOf(t);
      if (i >= 0) timers.splice(i, 1);
    },
  };
}

test("idle fires once, and the touch that wakes does nothing else", () => {
  const f = fake();
  const log = [];
  new Idle({ seconds: 10, onIdle: () => log.push("idle"), onWake: () => log.push("wake"), ...f });
  f.advance(9000);
  assert.deepEqual(log, []);
  f.advance(1000);
  assert.deepEqual(log, ["idle"]);
  const e = { stopped: false, stopPropagation() { this.stopped = true; }, preventDefault() {} };
  f.listeners.pointerdown(e);
  assert.deepEqual(log, ["idle", "wake"]);
  assert.equal(e.stopped, true);
  // The click that follows is swallowed too.
  const c = { stopped: false, stopPropagation() { this.stopped = true; }, preventDefault() {} };
  f.listeners.click(c);
  assert.equal(c.stopped, true);
  // Later touches pass through and keep it awake.
  f.advance(1000);
  const later = { stopped: false, stopPropagation() { this.stopped = true; }, preventDefault() {} };
  f.listeners.pointerdown(later);
  assert.equal(later.stopped, false);
  f.advance(9000);
  assert.deepEqual(log, ["idle", "wake"]);
});

test("zero seconds never goes idle", () => {
  const f = fake();
  const log = [];
  new Idle({ seconds: 0, onIdle: () => log.push("idle"), onWake: () => {}, ...f });
  f.advance(10 ** 9);
  assert.deepEqual(log, []);
});
