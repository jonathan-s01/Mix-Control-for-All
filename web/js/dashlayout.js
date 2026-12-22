// SPDX-License-Identifier: GPL-3.0-or-later WITH AdditionRef-Switchboard-AppStore-exception

// The parts of drawing a dashboard that need no page: sizes, theme colours, variables, and
// the words for banks. The server has already resolved the cascade, themes, templates,
// repeats and visibility (sb-ui); this only turns the resolved tree into things to draw.

const POINTS_PER_REM = 16;

/** Points (the app's unit) to rem, so the page still follows the browser's text size. */
export const rem = (points) => points / POINTS_PER_REM;

const NAMED = { small: 140, medium: 180, large: 220, huge: 300 };

/** {min, grow} in rem for a node's size: a name, exact points, or nothing. */
export function sizeOf(size) {
  if (size === "fill") return { min: 0, grow: true };
  if (typeof size === "number") return { min: rem(size), grow: false };
  if (typeof size === "string" && NAMED[size]) return { min: rem(NAMED[size]), grow: false };
  return { min: 0, grow: false };
}

const WEIGHTS = { regular: 400, medium: 500, semibold: 600, bold: 700, heavy: 800, black: 900, light: 300 };
export const weightOf = (name) => WEIGHTS[name] ?? 400;

/**
 * The page's custom properties for a theme, so the buttons and sliders the page already has
 * take the theme's colours. Tokens the theme lacks are left out and the page's own show.
 */
export function themeVars(theme) {
  const c = theme?.colors ?? {};
  const map = {
    "--back": c.surface,
    "--panel": c["surface.alt"],
    "--text": c.text,
    "--edge": c.outline,
    "--accent": c.accent,
    "--on-accent": c.surface,
    "--error": c.danger,
  };
  return Object.fromEntries(Object.entries(map).filter(([, v]) => v));
}

/** A typed variable: numbers and true or false are typed, anything else is text. */
export function coerce(value) {
  if (typeof value !== "string") return value;
  if (value === "true") return true;
  if (value === "false") return false;
  const t = value.trim();
  return t !== "" && Number.isFinite(Number(t)) ? Number(t) : value;
}

/** Splits "x32-main:ch/01/fader" into device and path; null for a plain value such as "3". */
export function splitTarget(target) {
  const i = target?.indexOf(":") ?? -1;
  return i < 0 ? null : [target.slice(0, i), target.slice(i + 1)];
}

/** "strip" for "strip:ch/09". */
export const baseId = (id) => id.split(":")[0];

/** "ch/09" for "strip:ch/09", or null for a node that was not repeated. */
export function itemPath(id) {
  const i = id.indexOf(":");
  return i < 0 ? null : id.slice(i + 1);
}

/** 9 for "strip:ch/09". */
export function itemNumber(id) {
  const n = Number(itemPath(id)?.split("/").pop());
  return Number.isInteger(n) ? n : null;
}

/** "Channels 9 to 16", from the repeated nodes now on show. */
export function bankText(children, paging) {
  const numbers = children.map((c) => itemNumber(c.id)).filter((n) => n !== null);
  const [page, total] = paging ?? [1, 1];
  if (!numbers.length) return `Page ${page} of ${total}`;
  const [first, last] = [numbers[0], numbers[numbers.length - 1]];
  return first === last ? `Channel ${first}` : `Channels ${first} to ${last}`;
}

/** The meter for a node: "x32-main:ch/01/meter" meters the strip "x32-main:ch/01". */
export const meterIdOf = (target) => target?.replace(/\/meter$/, "");

/** An address-safe key for where a dashboard comes from. */
export function sourceKey(source) {
  return source.builtin ? `builtin~${source.builtin}~${source.device}` : `file~${source.file}`;
}

/** The reverse of sourceKey, or null if the key is not one. */
export function sourceOf(key) {
  const [kind, a, b] = (key ?? "").split("~");
  if (kind === "builtin" && a && b) return { builtin: a, device: b };
  if (kind === "file" && a) return { file: a };
  return null;
}

/** Says what a rule or control did, for the announcer, with small numbers spoken plainly. */
export const chosen = (label) => `${label}, chosen.`;
