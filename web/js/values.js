// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// How values are spoken, typed and stepped. The same rules as the Rust core (sb-model:
// format.rs, entry.rs, step.rs and meter.rs), checked against spec/vectors/values.json.
//
// Values are as on the wire: numbers, booleans and strings. For a level, null is off.

/** Why typed input was refused. The message is meant to be spoken. */
export class EntryError extends Error {}

/** Rounds halves away from zero, as Rust does, and never gives minus zero. */
const round = (x) => Math.sign(x) * Math.round(Math.abs(x)) || 0;
/** One decimal place, without a trailing ".0". */
const oneDecimal = (x) => String(round(x * 10) / 10);

/** Speaks a level: "minus 12.5 dB", "plus 4 dB", or "off" for null. */
function speakDb(db, short) {
  if (db === null) return "off";
  const size = short ? String(Math.abs(round(db))) : oneDecimal(Math.abs(db));
  const sign = size === "0" ? "" : db < 0 ? "minus " : "plus ";
  return `${sign}${size}${short ? "" : " dB"}`;
}

function speakPan(pan) {
  const r = round(pan);
  if (r === 0) return "centre";
  return r < 0 ? `left ${-r}` : `right ${r}`;
}

const UNIT_WORDS = { percent: " percent", hz: " hertz", ms: " milliseconds", none: "" };

/** Speaks a value without its parameter name, for example "minus 6 dB". */
export function speakValue(def, value, short = false) {
  switch (def.kind) {
    case "level":
    case "meter":
      return speakDb(value, short);
    case "number":
      if (def.unit === "db") return speakDb(value, short);
      if (def.unit === "hz" && Math.abs(value) >= 1000) return `${oneDecimal(value / 1000)} kilohertz`;
      return def.unit === "pan" ? speakPan(value) : `${oneDecimal(value)}${UNIT_WORDS[def.unit]}`;
    case "toggle":
      return def.toggle_labels ? def.toggle_labels[value ? "on" : "off"] : value ? "on" : "off";
    case "enum":
    case "color":
      return def.options.find((o) => o.key === value)?.label ?? value;
    case "trigger":
      return "";
    default:
      return value === "" ? "blank" : String(value);
  }
}

/** Reads a plain number. Stricter than Number(), which accepts "" and "0x10". */
function plainNumber(s) {
  const n = /^[+-]?(\d+\.?\d*|\.\d+)(e[+-]?\d+)?$/.test(s) ? Number(s) : NaN;
  return Number.isFinite(n) ? n : undefined;
}

/** Reads "minus 6", "plus 4", "-6" or "+4". */
function signedNumber(s) {
  const [, word, rest] = /^(minus|plus)?(.*)$/s.exec(s.trim());
  const n = plainNumber(rest.trim());
  return n !== undefined && word === "minus" ? -n : n;
}

const inRange = (def, n) => n !== undefined && (!def.range || (n >= def.range.min && n <= def.range.max));

function parseLevel(def, s) {
  if (def.has_off && ["off", "-inf", "minus infinity", "-infinity"].includes(s)) return null;
  const n = signedNumber(s.replace(/db$/, ""));
  if (inRange(def, n)) return n;
  if (!def.range) throw new EntryError("Enter a level in dB.");
  const low = def.has_off ? "off" : speakDb(def.range.min);
  throw new EntryError(`Enter a level from ${low} to ${speakDb(def.range.max)}.`);
}

function parsePan(def, s) {
  const side = /^(left|l|right|r)(.*)$/s.exec(s);
  let n;
  if (["c", "centre", "center"].includes(s)) n = 0;
  else if (side) {
    n = plainNumber(side[2].trim());
    if (n !== undefined && side[1][0] === "l") n = -n;
  } else n = signedNumber(s);
  if (inRange(def, n)) return n;
  const { min, max } = def.range ?? { min: -100, max: 100 };
  throw new EntryError(
    `Enter a pan from ${speakPan(min)} to ${speakPan(max)}, centre, or a number from ${min} to ${max}. ` +
      "For example L30 or right 100.",
  );
}

const SUFFIXES = { db: ["db"], percent: ["%", "percent"], hz: ["khz", "hz", "hertz"], ms: ["ms", "milliseconds"] };

function parseNumber(def, s) {
  const suffix = (SUFFIXES[def.unit] ?? []).find((x) => s.endsWith(x)) ?? "";
  let n = signedNumber(s.slice(0, s.length - suffix.length));
  if (n !== undefined && suffix === "khz") n *= 1000;
  if (inRange(def, n)) return n;
  if (!def.range) throw new EntryError("Enter a number.");
  throw new EntryError(`Enter a value from ${speakValue(def, def.range.min)} to ${speakValue(def, def.range.max)}.`);
}

function parseToggle(def, s) {
  const { on, off } = def.toggle_labels ?? { on: "yes", off: "no" };
  if (s === on.toLowerCase()) return true;
  if (s === off.toLowerCase()) return false;
  if (s === "yes" || s === "true") return true;
  if (s === "no" || s === "false") return false;
  throw new EntryError(`Enter ${on} or ${off}.`);
}

function parseOption(def, s) {
  const o = def.options.find((x) => x.key.toLowerCase() === s || x.label.toLowerCase() === s);
  if (o) return o.key;
  throw new EntryError(`Choose one of: ${def.options.map((x) => x.label).join(", ")}.`);
}

/** Turns typed text into a value, or throws an EntryError that names what is allowed. */
export function parseEntry(def, typed) {
  if (def.readonly) throw new EntryError(`${def.name} is read only.`);
  const raw = typed.trim();
  const s = raw.toLowerCase();
  switch (def.kind) {
    case "level":
      return parseLevel(def, s);
    case "number":
      return def.unit === "pan" ? parsePan(def, s) : parseNumber(def, s);
    case "toggle":
      return parseToggle(def, s);
    case "enum":
    case "color":
      return parseOption(def, s);
    case "text":
      if (typeof def.max_len === "number" && [...raw].length > def.max_len) {
        throw new EntryError(`${def.name} can be at most ${def.max_len} characters.`);
      }
      return raw;
    case "trigger":
      throw new EntryError(`${def.name} is an action. Activate it instead of typing a value.`);
    default:
      throw new EntryError(`${def.name} is a meter and is read only.`);
  }
}

/** The value after a number of fine or coarse steps, or undefined if it cannot be stepped. */
export function stepValue(def, value, steps, size = "fine") {
  if (def.readonly || steps === 0) return undefined;
  if (def.kind === "enum" || def.kind === "color") {
    if (!def.options.length) return undefined;
    const i = Math.max(0, def.options.findIndex((o) => o.key === value));
    return def.options[Math.min(Math.max(i + steps, 0), def.options.length - 1)].key;
  }
  if (def.kind !== "level" && def.kind !== "number") return undefined;
  const step = (def.steps ?? (def.kind === "level" ? { fine: 0.5, coarse: 3 } : { fine: 1, coarse: 10 }))[size];
  const { min, max } = def.range ?? { min: -Number.MAX_VALUE, max: Number.MAX_VALUE };
  if (value === null) {
    // Up from off lands on a useful level first, then goes on from there.
    if (steps < 0) return null;
    const first = Math.min(Math.max(def.off_step_up ?? -60, min), max);
    return Math.min(first + step * (steps - 1), max);
  }
  if (def.log && def.kind === "number" && value > 0) {
    // Log scale: a step is a fraction of an octave.
    return Math.min(Math.max(value * 2 ** (step * steps), min), max);
  }
  const n = value + step * steps;
  if (def.has_off && n <= min) return null;
  return Math.min(Math.max(n, min), max);
}

/** Speaks a meter peak in dBFS (null is silence), for example "Vocal 1, peak minus 18". */
export function speakMeter(name, peak) {
  if (peak === null || peak < -90) return `${name}, no signal`;
  const r = round(peak);
  const level = r === 0 ? "0" : r < 0 ? `minus ${-r}` : `plus ${r}`;
  return `${name}, peak ${level}${peak >= -0.5 ? ", clipping" : ""}`;
}
