// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// Says things: through the screen reader with live regions, and aloud with the browser's own
// voice if that is turned on (spec 13).

/** Announcements within this many milliseconds are spoken together, newest of each kind. */
const GATHER = 60;
/** Old text is removed, so reading through the page does not find it. */
const CLEAR = 4000;

export class Announcer {
  /** `polite` waits its turn and `urgent` interrupts. `visible` shows the latest on screen. */
  constructor({ polite, urgent, visible, speech = globalThis.speechSynthesis }) {
    this.regions = { polite, urgent };
    this.visible = visible;
    this.speech = speech;
    this.aloud = false;
    this.queue = [];
    /** The latest messages, newest first, for the messages list. */
    this.log = [];
  }

  /** Says a plain sentence. `key` replaces an earlier one that has not been spoken yet. */
  say(text, { urgent = false, key = null } = {}) {
    if (!text) return;
    if (key) this.queue = this.queue.filter((q) => q.key !== key);
    this.queue.push({ text, urgent, key });
    this.timer ??= setTimeout(() => this.flush(), GATHER);
  }

  /** Says an announcement from the server. */
  announce(a) {
    const urgent = a.interrupt || a.priority === "high" || a.priority === "critical";
    this.say(a.text, { urgent, key: a.coalesce_key });
  }

  flush() {
    this.timer = null;
    const said = this.queue;
    this.queue = [];
    for (const kind of ["urgent", "polite"]) {
      const text = said.filter((q) => q.urgent === (kind === "urgent")).map((q) => q.text);
      if (!text.length) continue;
      // A new element each time, so the same words twice are spoken twice.
      const region = this.regions[kind];
      const p = region.ownerDocument.createElement("p");
      p.textContent = text.join(" ");
      region.append(p);
      setTimeout(() => p.remove(), CLEAR);
      if (this.aloud && this.speech) {
        if (kind === "urgent") this.speech.cancel();
        this.speech.speak(new SpeechSynthesisUtterance(p.textContent));
      }
    }
    this.log = [...said.map((q) => q.text).reverse(), ...this.log].slice(0, 50);
    this.visible.textContent = said.at(-1).text;
  }
}
