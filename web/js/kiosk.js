// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// Kiosk mode for wall panels (spec/dashboards.md 11): one dashboard, full screen, no way back
// to the rest of the app without the PIN. Idle returns to a home view and dims; the screen
// stays awake where the browser allows it; the connection comes back by itself (client.js).
//
// The PIN only keeps people from wandering off the panel by accident. It is kept in this
// browser, so anyone who can open the browser's developer tools can get past it. Lock the
// device to the browser (Guided Access on iPad, kiosk mode on Android or Chrome) for that.

const K = [
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
  0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
  0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
  0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/** SHA-256 of text, as hex. crypto.subtle is not there on plain http, which a local server is. */
export function sha256(text) {
  const data = new TextEncoder().encode(text);
  const len = data.length;
  const padded = new Uint8Array((((len + 9 + 63) >> 6) << 6));
  padded.set(data);
  padded[len] = 0x80;
  const view = new DataView(padded.buffer);
  view.setUint32(padded.length - 8, Math.floor((len * 8) / 2 ** 32));
  view.setUint32(padded.length - 4, (len * 8) >>> 0);
  const h = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
  const w = new Uint32Array(64);
  const rr = (x, n) => (x >>> n) | (x << (32 - n));
  for (let off = 0; off < padded.length; off += 64) {
    for (let i = 0; i < 16; i++) w[i] = view.getUint32(off + i * 4);
    for (let i = 16; i < 64; i++) {
      const s0 = rr(w[i - 15], 7) ^ rr(w[i - 15], 18) ^ (w[i - 15] >>> 3);
      const s1 = rr(w[i - 2], 17) ^ rr(w[i - 2], 19) ^ (w[i - 2] >>> 10);
      w[i] = (w[i - 16] + s0 + w[i - 7] + s1) >>> 0;
    }
    let [a, b, c, d, e, f, g, hh] = h;
    for (let i = 0; i < 64; i++) {
      const t1 = (hh + (rr(e, 6) ^ rr(e, 11) ^ rr(e, 25)) + ((e & f) ^ (~e & g)) + K[i] + w[i]) >>> 0;
      const t2 = ((rr(a, 2) ^ rr(a, 13) ^ rr(a, 22)) + ((a & b) ^ (a & c) ^ (b & c))) >>> 0;
      [hh, g, f, e, d, c, b, a] = [g, f, e, (d + t1) >>> 0, c, b, a, (t1 + t2) >>> 0];
    }
    [a, b, c, d, e, f, g, hh].forEach((v, i) => (h[i] = (h[i] + v) >>> 0));
  }
  return h.map((x) => x.toString(16).padStart(8, "0")).join("");
}

export const DEFAULTS = { enabled: false, source: "", screen: "", home: "", idleSeconds: 120, dim: true, salt: "", pin: "" };

export function loadKiosk(storage = globalThis.localStorage) {
  try {
    return { ...DEFAULTS, ...JSON.parse(storage.getItem("switchboard-kiosk") ?? "{}") };
  } catch {
    return { ...DEFAULTS };
  }
}

export function saveKiosk(settings, storage = globalThis.localStorage) {
  try {
    storage.setItem("switchboard-kiosk", JSON.stringify(settings));
  } catch {
    // It still works until the page closes.
  }
}

/** A PIN is 4 to 12 digits. Returns a sentence about what is wrong, or "". */
export function pinProblem(pin) {
  return /^\d{4,12}$/.test(pin) ? "" : "The PIN must be 4 to 12 digits.";
}

/** Stores a PIN as a salted hash. */
export function setPin(settings, pin, salt) {
  settings.salt = salt;
  settings.pin = sha256(`${salt}:${pin}`);
}

export function checkPin(settings, pin) {
  return Boolean(settings.pin) && sha256(`${settings.salt}:${pin}`) === settings.pin;
}

/** The address the kiosk shows. */
export function kioskAddress(k) {
  const part = (x) => encodeURIComponent(x ?? "");
  return `#/dash/${part(k.source)}/${part(k.screen)}/${part(k.home)}`;
}

/**
 * Watches for idleness. After `idleSeconds` without a touch or key it calls `onIdle` once;
 * the next touch calls `onWake`, and that touch does nothing else, so waking a dim panel
 * never presses a button. `seconds` of 0 never goes idle.
 */
export class Idle {
  constructor({ seconds, onIdle, onWake, target = globalThis, now = () => Date.now(), setTimer = setTimeout, clearTimer = clearTimeout }) {
    Object.assign(this, { seconds, onIdle, onWake, target, now });
    // Called without `this`, which the browser's own timers insist on.
    this.setTimer = (fn, ms) => setTimer(fn, ms);
    this.clearTimer = (t) => clearTimer(t);
    this.idle = false;
    this.swallowUntil = 0;
    this.seen = (e) => this.touched(e);
    for (const t of ["pointerdown", "keydown", "click", "touchstart"]) target.addEventListener(t, this.seen, true);
    this.arm();
  }

  arm() {
    this.clearTimer(this.timer);
    if (this.seconds > 0) {
      this.timer = this.setTimer(() => {
        this.idle = true;
        this.onIdle();
      }, this.seconds * 1000);
    }
  }

  touched(e) {
    if (this.idle) {
      this.idle = false;
      this.swallowUntil = this.now() + 600;
      this.onWake();
      e.stopPropagation?.();
      e.preventDefault?.();
    } else if (this.now() < this.swallowUntil) {
      // The rest of the touch that woke it: the click that follows a press.
      e.stopPropagation?.();
      e.preventDefault?.();
      return;
    }
    this.arm();
  }

  stop() {
    this.clearTimer(this.timer);
    for (const t of ["pointerdown", "keydown", "click", "touchstart"]) this.target.removeEventListener(t, this.seen, true);
  }
}
